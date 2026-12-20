use {
    super::{Client, GraphError, Result},
    crate::{Service, store::SyncStore},
    moonmail_core::MailboxRole,
    moonmail_store::GraphFolder,
    serde::Deserialize,
    std::collections::{HashMap, HashSet},
    url::Url,
};

const MAX_FOLDER_DEPTH: usize = 32;
const MAX_FOLDER_PAGES: usize = 128;

const WELL_KNOWN_ROLES: &[(&str, MailboxRole)] = &[
    ("inbox", MailboxRole::Inbox),
    ("drafts", MailboxRole::Drafts),
    ("sentitems", MailboxRole::Sent),
    ("deleteditems", MailboxRole::Trash),
    ("junkemail", MailboxRole::Junk),
    ("archive", MailboxRole::Archive),
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MailFolder {
    id: String,
    display_name: String,
    #[serde(default)]
    child_folder_count: u32,
    #[serde(default)]
    well_known_name: Option<String>,
}

#[derive(Deserialize)]
struct FolderPage {
    value: Vec<MailFolder>,
    #[serde(rename = "@odata.nextLink")]
    next_link: Option<String>,
}

#[derive(Deserialize)]
struct WellKnownId {
    id: String,
}

impl Client {
    /// Discover the full `/me/mailFolders` tree (including nested child folders)
    /// and map Microsoft well-known folders to `MailboxRole`.
    pub(crate) fn refresh_folders(
        &self,
        store: &mut SyncStore<'_>,
        account: &str,
    ) -> crate::Result<()> {
        let well_known = self.well_known_roles()?;
        let mut folders = Vec::new();
        let mut visited = HashSet::new();
        let mut root_url = self.endpoint(&["me", "mailFolders"])?;
        root_url
            .query_pairs_mut()
            .append_pair("$top", "100")
            .append_pair("$select", "id,displayName,childFolderCount,wellKnownName");
        self.walk_folder_level(root_url, &[], 0, &well_known, &mut visited, &mut folders)?;
        let account = account.to_owned();
        store.write_low("graph_folders", move |archive| {
            archive.graph_folders(&account, &folders)
        })?;
        Ok(())
    }

    pub(super) fn well_known_folder_id(&self, role: MailboxRole) -> Result<Option<String>> {
        let Some(&(name, _)) = WELL_KNOWN_ROLES.iter().find(|&&(_, r)| r == role) else {
            return Ok(None);
        };
        let mut url = self.endpoint(&["me", "mailFolders", name])?;
        url.query_pairs_mut().append_pair("$select", "id");
        match self.get_json::<WellKnownId>(url, Service::Mail) {
            Ok(found) if !found.id.is_empty() => Ok(Some(found.id)),
            Ok(_) | Err(GraphError::NotFound) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) fn folder_exists(&self, folder_id: &str) -> Result<bool> {
        let mut url = self.endpoint(&["me", "mailFolders", folder_id])?;
        url.query_pairs_mut().append_pair("$select", "id");
        match self.get_json::<WellKnownId>(url, Service::Mail) {
            Ok(found) => Ok(found.id == folder_id),
            Err(GraphError::NotFound) => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn well_known_roles(&self) -> Result<HashMap<String, MailboxRole>> {
        let mut roles = HashMap::new();
        for &(name, role) in WELL_KNOWN_ROLES {
            let mut url = self.endpoint(&["me", "mailFolders", name])?;
            url.query_pairs_mut().append_pair("$select", "id");
            match self.get_json::<WellKnownId>(url, Service::Mail) {
                Ok(found) if !found.id.is_empty() => {
                    roles.insert(found.id, role);
                },
                // Optional well-known folders (such as archive) may not exist yet.
                Ok(_) | Err(GraphError::NotFound) => {},
                Err(error) => return Err(error),
            }
        }
        Ok(roles)
    }

    fn walk_folder_level(
        &self,
        first_url: Url,
        prefix: &[String],
        depth: usize,
        well_known: &HashMap<String, MailboxRole>,
        visited: &mut HashSet<String>,
        out: &mut Vec<GraphFolder>,
    ) -> Result<()> {
        if depth > MAX_FOLDER_DEPTH {
            return Err(GraphError::Protocol("folder nesting exceeds depth limit"));
        }
        let mut next = Some(first_url);
        let mut pages = 0usize;
        while let Some(url) = next.take() {
            pages += 1;
            if pages > MAX_FOLDER_PAGES {
                return Err(GraphError::Protocol("folder listing exceeds page limit"));
            }
            let page: FolderPage = self.get_json(url, Service::Mail)?;
            for folder in page.value {
                if folder.id.is_empty()
                    || folder.display_name.contains('\0')
                    || !visited.insert(folder.id.clone())
                {
                    return Err(GraphError::Protocol("invalid or cyclic mail folder"));
                }
                let escaped = escape_segment(&folder.display_name);
                let mut parts = prefix.to_vec();
                parts.push(escaped);
                let role = well_known
                    .get(&folder.id)
                    .copied()
                    .or_else(|| {
                        folder
                            .well_known_name
                            .as_deref()
                            .and_then(role_from_well_known_name)
                    })
                    .or_else(|| {
                        (depth == 0)
                            .then(|| role_from_display_name(&folder.display_name))
                            .flatten()
                    });
                out.push(GraphFolder {
                    remote: folder.id.clone(),
                    path: parts.join("/"),
                    role,
                });
                if folder.child_folder_count > 0 {
                    let mut child_url =
                        self.endpoint(&["me", "mailFolders", &folder.id, "childFolders"])?;
                    child_url
                        .query_pairs_mut()
                        .append_pair("$top", "100")
                        .append_pair("$select", "id,displayName,childFolderCount,wellKnownName");
                    self.walk_folder_level(child_url, &parts, depth + 1, well_known, visited, out)?;
                }
            }
            if let Some(link) = page.next_link {
                next = Some(self.resolve_link(&link)?);
            }
        }
        Ok(())
    }
}

pub(crate) fn escape_segment(name: &str) -> String {
    name.replace('%', "%25").replace('/', "%2F")
}

pub(crate) fn unescape_segment(segment: &str) -> String {
    segment.replace("%2F", "/").replace("%25", "%")
}

fn role_from_well_known_name(name: &str) -> Option<MailboxRole> {
    match name.to_ascii_lowercase().as_str() {
        "inbox" => Some(MailboxRole::Inbox),
        "drafts" => Some(MailboxRole::Drafts),
        "sentitems" => Some(MailboxRole::Sent),
        "deleteditems" => Some(MailboxRole::Trash),
        "junkemail" => Some(MailboxRole::Junk),
        "archive" => Some(MailboxRole::Archive),
        _ => None,
    }
}

fn role_from_display_name(name: &str) -> Option<MailboxRole> {
    match name.to_ascii_lowercase().as_str() {
        "inbox" => Some(MailboxRole::Inbox),
        "drafts" => Some(MailboxRole::Drafts),
        "sent items" => Some(MailboxRole::Sent),
        "deleted items" => Some(MailboxRole::Trash),
        "junk email" => Some(MailboxRole::Junk),
        "archive" => Some(MailboxRole::Archive),
        _ => None,
    }
}
