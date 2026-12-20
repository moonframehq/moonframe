use {
    super::{FakeFolder, FakeMessage, ServerContext, State},
    base64::Engine,
    serde_json::{Value, json},
    std::{collections::HashMap, io::Write, net::TcpStream, sync::atomic::Ordering, thread},
};

pub(super) fn dispatch(
    stream: &mut TcpStream,
    ctx: &ServerContext,
    method: &str,
    path: &str,
    query: &str,
    body: &[u8],
) {
    // Raw MIME download: GET /me/messages/{id}/$value
    if method == "GET"
        && let Some(rest) = path.strip_prefix("/me/messages/")
        && let Some(id) = rest.strip_suffix("/$value")
    {
        ctx.value_fetches.fetch_add(1, Ordering::AcqRel);
        let (delay, raw) = {
            let Ok(s) = ctx.state.lock() else { return };
            (
                s.value_delay,
                s.messages.get(id).map(|m| m.raw_mime.clone()),
            )
        };
        if !delay.is_zero() {
            thread::sleep(delay);
        }
        match raw {
            Some(bytes) => {
                write_response(stream, 200, &[("Content-Type", "message/rfc822")], &bytes)
            },
            None => write_not_found(stream),
        }
        return;
    }

    // Send mail: POST /me/sendMail
    if method == "POST" && path == "/me/sendMail" {
        let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(body) else {
            write_response(stream, 400, &[], br#"{"error":{"code":"BadRequest"}}"#);
            return;
        };
        if let Ok(mut s) = ctx.state.lock() {
            s.sent_mimes.push(decoded);
        }
        write_response(stream, 202, &[], b"");
        return;
    }

    // Delta sync: GET /me/mailFolders/{id}/messages/delta
    if method == "GET"
        && let Some(rest) = path.strip_prefix("/me/mailFolders/")
        && let Some(folder_id) = rest.strip_suffix("/messages/delta")
    {
        handle_delta(stream, ctx, folder_id, query);
        return;
    }

    if handle_folders(stream, ctx, method, path, body) {
        return;
    }

    if handle_attachments(stream, ctx, method, path, body) {
        return;
    }

    if handle_messages(stream, ctx, method, path, body) {
        return;
    }

    write_response(stream, 404, &[], br#"{"error":{"code":"NotFound"}}"#);
}

fn handle_folders(
    stream: &mut TcpStream,
    ctx: &ServerContext,
    method: &str,
    path: &str,
    body: &[u8],
) -> bool {
    // Child folders: GET/POST /me/mailFolders/{id}/childFolders
    if let Some(rest) = path.strip_prefix("/me/mailFolders/")
        && let Some(parent_id) = rest.strip_suffix("/childFolders")
    {
        if method == "GET" {
            let Ok(s) = ctx.state.lock() else { return true };
            let children: Vec<Value> = s
                .folders
                .iter()
                .filter(|f| f.parent_id.as_deref() == Some(parent_id))
                .map(|f| folder_json(&s, f))
                .collect();
            write_json(stream, 200, &json!({ "value": children }));
            return true;
        }
        if method == "POST" {
            let Ok(payload) = serde_json::from_slice::<Value>(body) else {
                write_response(stream, 400, &[], b"{}");
                return true;
            };
            let name = payload["displayName"].as_str().unwrap_or("").to_owned();
            let Ok(mut s) = ctx.state.lock() else {
                return true;
            };
            s.id_seq += 1;
            let id = format!("fld-custom-{}", s.id_seq);
            s.folders.push(FakeFolder {
                id: id.clone(),
                display_name: name,
                parent_id: Some(parent_id.to_owned()),
                well_known: None,
            });
            write_json(stream, 201, &json!({ "id": id }));
            return true;
        }
    }

    // Root folders: GET/POST /me/mailFolders
    if path == "/me/mailFolders" {
        if method == "GET" {
            let Ok(s) = ctx.state.lock() else { return true };
            let roots: Vec<Value> = s
                .folders
                .iter()
                .filter(|f| f.parent_id.is_none())
                .map(|f| folder_json(&s, f))
                .collect();
            write_json(stream, 200, &json!({ "value": roots }));
            return true;
        }
        if method == "POST" {
            let Ok(payload) = serde_json::from_slice::<Value>(body) else {
                write_response(stream, 400, &[], b"{}");
                return true;
            };
            let name = payload["displayName"].as_str().unwrap_or("").to_owned();
            let Ok(mut s) = ctx.state.lock() else {
                return true;
            };
            s.id_seq += 1;
            let id = format!("fld-custom-{}", s.id_seq);
            s.folders.push(FakeFolder {
                id: id.clone(),
                display_name: name,
                parent_id: None,
                well_known: None,
            });
            write_json(stream, 201, &json!({ "id": id }));
            return true;
        }
    }

    // Single folder: GET/PATCH/DELETE /me/mailFolders/{id_or_wellknown}
    if let Some(id_or_wk) = path.strip_prefix("/me/mailFolders/")
        && !id_or_wk.contains('/')
    {
        if method == "GET" {
            let Ok(s) = ctx.state.lock() else { return true };
            let found = s.folders.iter().find(|f| {
                f.id == id_or_wk
                    || f.well_known
                        .as_deref()
                        .is_some_and(|wk| wk.eq_ignore_ascii_case(id_or_wk))
            });
            match found {
                Some(f) => write_json(stream, 200, &folder_json(&s, f)),
                None => write_not_found(stream),
            }
            return true;
        }
        if method == "PATCH" {
            let Ok(payload) = serde_json::from_slice::<Value>(body) else {
                write_response(stream, 400, &[], b"{}");
                return true;
            };
            let Ok(mut s) = ctx.state.lock() else {
                return true;
            };
            if let Some(f) = s.folders.iter_mut().find(|f| f.id == id_or_wk) {
                if let Some(name) = payload["displayName"].as_str() {
                    f.display_name = name.to_owned();
                }
                let cloned = f.clone();
                let out = folder_json(&s, &cloned);
                write_json(stream, 200, &out);
            } else {
                write_not_found(stream);
            }
            return true;
        }
        if method == "DELETE" {
            let Ok(mut s) = ctx.state.lock() else {
                return true;
            };
            let before = s.folders.len();
            s.folders.retain(|f| f.id != id_or_wk);
            if s.folders.len() < before {
                write_response(stream, 204, &[], b"");
            } else {
                write_not_found(stream);
            }
            return true;
        }
    }

    false
}

fn handle_attachments(
    stream: &mut TcpStream,
    ctx: &ServerContext,
    method: &str,
    path: &str,
    body: &[u8],
) -> bool {
    let Some(rest) = path.strip_prefix("/me/messages/") else {
        return false;
    };
    if let Some(id) = rest.strip_suffix("/attachments") {
        if method == "GET" {
            let Ok(s) = ctx.state.lock() else { return true };
            let Some(msg) = s.messages.get(id) else {
                write_not_found(stream);
                return true;
            };
            let list: Vec<Value> = msg
                .attachments
                .iter()
                .map(|(att_id, name, _)| json!({ "id": att_id, "name": name }))
                .collect();
            write_json(stream, 200, &json!({ "value": list }));
            return true;
        }
        if method == "POST" {
            let Ok(payload) = serde_json::from_slice::<Value>(body) else {
                write_response(stream, 400, &[], b"{}");
                return true;
            };
            let name = payload["name"].as_str().unwrap_or("attachment").to_owned();
            let encoded = payload["contentBytes"].as_str().unwrap_or("");
            let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(encoded) else {
                write_response(stream, 400, &[], b"{}");
                return true;
            };
            let Ok(mut s) = ctx.state.lock() else {
                return true;
            };
            s.id_seq += 1;
            let att_id = format!("att-{}", s.id_seq);
            let ck = format!("ck-{}", s.id_seq);
            if let Some(msg) = s.messages.get_mut(id) {
                msg.attachments.push((att_id.clone(), name, bytes));
                s.change_keys.insert(id.to_owned(), ck);
                write_json(stream, 201, &json!({ "id": att_id }));
            } else {
                write_not_found(stream);
            }
            return true;
        }
    }
    if method == "DELETE"
        && let Some((id, att_id)) = rest.split_once("/attachments/")
        && !att_id.contains('/')
    {
        let Ok(mut s) = ctx.state.lock() else {
            return true;
        };
        if let Some(msg) = s.messages.get_mut(id) {
            let before = msg.attachments.len();
            msg.attachments.retain(|(a, _, _)| a != att_id);
            if msg.attachments.len() < before {
                write_response(stream, 204, &[], b"");
            } else {
                write_not_found(stream);
            }
        } else {
            write_not_found(stream);
        }
        return true;
    }
    false
}

fn handle_messages(
    stream: &mut TcpStream,
    ctx: &ServerContext,
    method: &str,
    path: &str,
    body: &[u8],
) -> bool {
    // Create draft: POST /me/messages
    if method == "POST" && path == "/me/messages" {
        if ctx.reject_next_draft.swap(false, Ordering::AcqRel) {
            write_response(
                stream,
                400,
                &[],
                br#"{"error":{"code":"ErrorInvalidRequest","message":"Rejected draft"}}"#,
            );
            return true;
        }
        let Ok(payload) = serde_json::from_slice::<Value>(body) else {
            write_response(stream, 400, &[], b"{}");
            return true;
        };
        let Ok(mut s) = ctx.state.lock() else {
            return true;
        };
        s.id_seq += 1;
        let id = format!("imm-draft-{}", s.id_seq);
        let ck = format!("ck-{}", s.id_seq);
        let subject = payload["subject"].as_str().unwrap_or("").to_owned();
        let text = payload["body"]["content"].as_str().unwrap_or("").to_owned();
        let rfc_id = payload["internetMessageId"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("<{id}@contoso.test>"));
        let raw = format!(
            "From: me@contoso.test\r\nSubject: {subject}\r\nMessage-ID: {rfc_id}\r\n\r\n{text}\r\n"
        )
        .into_bytes();
        s.change_keys.insert(id.clone(), ck);
        s.messages.insert(
            id.clone(),
            FakeMessage {
                id: id.clone(),
                folder_id: "fld-drafts".into(),
                is_read: true,
                flagged: false,
                categories: Vec::new(),
                received_at: "2026-12-01T12:00:00Z".into(),
                raw_mime: raw,
                is_draft: true,
                subject,
                body: text,
                attachments: Vec::new(),
            },
        );
        s.pending_delta
            .entry("fld-drafts".into())
            .or_default()
            .0
            .push(id.clone());
        drop(s);
        if ctx.drop_after_draft_create.swap(false, Ordering::AcqRel) {
            // Simulate a dropped connection after the server committed the draft.
            return true;
        }
        write_json(stream, 201, &json!({ "id": id }));
        return true;
    }

    // Move or copy: POST /me/messages/{id}/move or /copy
    if method == "POST"
        && let Some(rest) = path.strip_prefix("/me/messages/")
        && let Some((id, action)) = rest.rsplit_once('/')
        && matches!(action, "move" | "copy")
    {
        let Ok(payload) = serde_json::from_slice::<Value>(body) else {
            write_response(stream, 400, &[], b"{}");
            return true;
        };
        let Some(dest) = payload["destinationId"].as_str() else {
            write_response(stream, 400, &[], b"{}");
            return true;
        };
        let Ok(mut s) = ctx.state.lock() else {
            return true;
        };
        if action == "move" {
            if let Some(msg) = s.messages.get_mut(id) {
                let old = std::mem::replace(&mut msg.folder_id, dest.to_owned());
                s.pending_delta
                    .entry(old)
                    .or_default()
                    .1
                    .push(id.to_owned());
                s.pending_delta
                    .entry(dest.to_owned())
                    .or_default()
                    .0
                    .push(id.to_owned());
                // With Prefer: IdType="ImmutableId", the ID stays identical across moves!
                write_json(stream, 201, &json!({ "id": id }));
            } else {
                write_not_found(stream);
            }
        } else if let Some(orig) = s.messages.get(id).cloned() {
            s.id_seq += 1;
            let new_id = format!("imm-copy-{}", s.id_seq);
            let mut copy = orig;
            copy.id = new_id.clone();
            copy.folder_id = dest.to_owned();
            s.messages.insert(new_id.clone(), copy);
            s.pending_delta
                .entry(dest.to_owned())
                .or_default()
                .0
                .push(new_id.clone());
            write_json(stream, 201, &json!({ "id": new_id }));
        } else {
            write_not_found(stream);
        }
        return true;
    }

    // Single message: GET/PATCH/DELETE /me/messages/{id}
    if let Some(id) = path.strip_prefix("/me/messages/")
        && !id.contains('/')
    {
        if method == "GET" {
            if ctx.fail_next_get_message.swap(false, Ordering::AcqRel) {
                write_response(
                    stream,
                    500,
                    &[],
                    br#"{"error":{"code":"ErrorInternalServerError"}}"#,
                );
                return true;
            }
            let Ok(s) = ctx.state.lock() else { return true };
            match s.messages.get(id) {
                Some(m) => write_json(stream, 200, &message_json(&s, m)),
                None => write_not_found(stream),
            }
            return true;
        }
        if method == "PATCH" {
            let Ok(payload) = serde_json::from_slice::<Value>(body) else {
                write_response(stream, 400, &[], b"{}");
                return true;
            };
            let Ok(mut s) = ctx.state.lock() else {
                return true;
            };
            let next_ck = {
                s.id_seq += 1;
                format!("ck-{}", s.id_seq)
            };
            let updated = if let Some(m) = s.messages.get_mut(id) {
                if let Some(read) = payload.get("isRead").and_then(Value::as_bool) {
                    m.is_read = read;
                }
                if let Some(status) = payload
                    .get("flag")
                    .and_then(|f| f.get("flagStatus"))
                    .and_then(Value::as_str)
                {
                    m.flagged = status.eq_ignore_ascii_case("flagged");
                }
                if let Some(cats) = payload.get("categories").and_then(Value::as_array) {
                    m.categories = cats
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect();
                }
                if let Some(subject) = payload.get("subject").and_then(Value::as_str) {
                    m.subject = subject.to_owned();
                }
                if let Some(content) = payload
                    .get("body")
                    .and_then(|b| b.get("content"))
                    .and_then(Value::as_str)
                {
                    m.body = content.to_owned();
                }
                Some(m.clone())
            } else {
                None
            };
            if let Some(m) = updated {
                s.change_keys.insert(id.to_owned(), next_ck);
                let out = message_json(&s, &m);
                write_json(stream, 200, &out);
            } else {
                write_not_found(stream);
            }
            return true;
        }
        if method == "DELETE" {
            let Ok(mut s) = ctx.state.lock() else {
                return true;
            };
            if let Some(msg) = s.messages.remove(id) {
                s.change_keys.remove(id);
                s.pending_delta
                    .entry(msg.folder_id)
                    .or_default()
                    .1
                    .push(id.to_owned());
                drop(s);
                if ctx.drop_after_delete.swap(false, Ordering::AcqRel) {
                    return true;
                }
                write_response(stream, 204, &[], b"");
            } else {
                write_not_found(stream);
            }
            return true;
        }
    }

    false
}

fn handle_delta(stream: &mut TcpStream, ctx: &ServerContext, folder_id: &str, query: &str) {
    let params: HashMap<&str, &str> = query
        .split('&')
        .filter(|s| !s.is_empty())
        .filter_map(|kv| kv.split_once('='))
        .collect();
    let deltatoken = params.get("$deltatoken").copied();
    let skip: usize = params
        .get("$skip")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);

    if deltatoken.is_some() {
        if ctx.expire_410.swap(false, Ordering::AcqRel) {
            write_response(
                stream,
                410,
                &[],
                br#"{"error":{"code":"SyncStateNotFound","message":"Delta token expired"}}"#,
            );
            return;
        }
        if ctx.expire_sync_state.swap(false, Ordering::AcqRel) {
            write_response(
                stream,
                400,
                &[],
                br#"{"error":{"code":"syncStateNotFound","message":"Sync state not found"}}"#,
            );
            return;
        }
    }

    let Ok(mut s) = ctx.state.lock() else { return };
    if let Some(tok) = deltatoken {
        if s.valid_tokens.get(tok).map(String::as_str) != Some(folder_id) {
            write_response(
                stream,
                410,
                &[],
                br#"{"error":{"code":"syncStateNotFound"}}"#,
            );
            return;
        }
        let (upserts, removals) = s.pending_delta.remove(folder_id).unwrap_or_default();
        let mut items = Vec::new();
        for id in upserts {
            if let Some(m) = s.messages.get(&id)
                && m.folder_id == folder_id
            {
                items.push(message_json(&s, m));
            }
        }
        for id in removals {
            items.push(json!({
                "id": id,
                "@removed": { "reason": "changed" },
            }));
        }
        s.token_seq += 1;
        let next_token = format!("dt-{}-{}", folder_id, s.token_seq);
        s.valid_tokens
            .insert(next_token.clone(), folder_id.to_owned());
        let delta_link = format!(
            "{}me/mailFolders/{folder_id}/messages/delta?$deltatoken={next_token}",
            ctx.base_url
        );
        write_json(
            stream,
            200,
            &json!({ "value": items, "@odata.deltaLink": delta_link }),
        );
        return;
    }

    // Initial / full sync with pagination.
    let mut folder_msgs: Vec<FakeMessage> = s
        .messages
        .values()
        .filter(|m| m.folder_id == folder_id)
        .cloned()
        .collect();
    folder_msgs.sort_by(|a, b| a.id.cmp(&b.id));
    let page_size = s.page_size;
    let slice = folder_msgs
        .get(skip..)
        .unwrap_or(&[])
        .iter()
        .take(page_size)
        .map(|m| message_json(&s, m))
        .collect::<Vec<_>>();
    let next_skip = skip + slice.len();
    if next_skip < folder_msgs.len() {
        let next_link = format!(
            "{}me/mailFolders/{folder_id}/messages/delta?$skip={next_skip}",
            ctx.base_url
        );
        write_json(
            stream,
            200,
            &json!({ "value": slice, "@odata.nextLink": next_link }),
        );
    } else {
        s.pending_delta.remove(folder_id);
        s.token_seq += 1;
        let next_token = format!("dt-{}-{}", folder_id, s.token_seq);
        s.valid_tokens
            .insert(next_token.clone(), folder_id.to_owned());
        let delta_link = format!(
            "{}me/mailFolders/{folder_id}/messages/delta?$deltatoken={next_token}",
            ctx.base_url
        );
        write_json(
            stream,
            200,
            &json!({ "value": slice, "@odata.deltaLink": delta_link }),
        );
    }
}

fn folder_json(s: &State, f: &FakeFolder) -> Value {
    let child_count = s
        .folders
        .iter()
        .filter(|c| c.parent_id.as_deref() == Some(f.id.as_str()))
        .count();
    json!({
        "id": f.id,
        "displayName": f.display_name,
        "childFolderCount": child_count,
        "wellKnownName": f.well_known,
    })
}

fn message_json(s: &State, m: &FakeMessage) -> Value {
    let change_key = s
        .change_keys
        .get(&m.id)
        .map(String::as_str)
        .unwrap_or("ck-0");
    json!({
        "id": m.id,
        "parentFolderId": m.folder_id,
        "isRead": m.is_read,
        "flag": { "flagStatus": if m.flagged { "flagged" } else { "notFlagged" } },
        "categories": m.categories,
        "receivedDateTime": m.received_at,
        "isDraft": m.is_draft,
        "changeKey": change_key,
    })
}

fn write_not_found(stream: &mut TcpStream) {
    write_response(
        stream,
        404,
        &[],
        br#"{"error":{"code":"ErrorItemNotFound"}}"#,
    );
}

pub(super) fn write_json(stream: &mut TcpStream, status: u16, value: &Value) {
    let bytes = value.to_string().into_bytes();
    write_response(
        stream,
        status,
        &[("Content-Type", "application/json")],
        &bytes,
    );
}

pub(super) fn write_response(
    stream: &mut TcpStream,
    status: u16,
    headers: &[(&str, &str)],
    body: &[u8],
) {
    let mut header = format!(
        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in headers {
        header.push_str(&format!("{k}: {v}\r\n"));
    }
    header.push_str("\r\n");
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}
