use super::*;

#[test]
fn windows_setup_offers_only_windows_commands_and_installs_by_agent_id() {
    let (_dir, mut ws) = simple();
    let mut setup = ready(json!({
        "windows_commands": { "codex": "npm.cmd install --ignore-scripts -g example@1" },
        "installable": [],
    }));
    publish(&mut ws, json!([]), setup.clone(), json!([]));
    let card = drawn(&ws, SETUP);
    assert!(card.contains("PowerShell") && card.contains("Node.js"));
    assert!(card.contains("npm.cmd install") && card.contains("download_cli.ps1"));
    assert!(!card.contains("bash") && !card.contains("install.sh"));
    setup["installable"] = json!(["codex"]);
    publish(&mut ws, json!([]), setup.clone(), json!([]));
    let sent = press(&mut ws, SETUP, "Install");
    assert!(
        sent.iter()
            .any(|msg| msg.get("install") == Some(&"codex".into()))
    );
    setup["looked"] = json!("failed");
    publish(&mut ws, json!([]), setup, json!([]));
    assert!(drawn(&ws, SETUP).contains("sheprd-acp.exe"));
}
