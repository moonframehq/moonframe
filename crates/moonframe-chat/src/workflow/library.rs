//! Kept beside the profile's chats, outside generated windows and shares.
use {
    super::spec::Spec,
    anyhow::{Context, Result, bail, ensure},
    herdr_chat_protocol::CommandId,
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
    std::{
        fs::{self, File},
        io::{ErrorKind, Read, Write},
        os::unix::fs::DirBuilderExt,
        path::Path,
    },
};

#[derive(Serialize, Deserialize)]
pub(super) struct Item {
    pub id: String,
    pub revision: u64,
    pub spec: Spec,
    // The creation time disambiguates a deleted UI whose number was reused.
    pub seed: Option<Seed>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Seed {
    id: String,
    created: String,
}

const CAPACITY: usize = 100;
const MAX_BYTES: u64 = 8 << 20;

pub(super) fn read(dir: &Path) -> Result<Vec<Item>> {
    let file = match File::open(dir.join("library.json")) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut raw = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut raw)?;
    ensure!(
        raw.len() as u64 <= MAX_BYTES,
        "Workflow library exceeds 8 MiB"
    );
    let items: Vec<Item> = serde_json::from_slice(&raw)?;
    ensure!(items.len() <= CAPACITY, "Too many workflows");
    Ok(items)
}

pub(super) fn list(items: &[Item]) -> Value {
    let rows: Vec<_> = items.iter().map(|item| {
        json!({"id":item.id,"revision":item.revision,"title":item.spec.title,"agent":item.spec.agent,"model":item.spec.model,
            "linked":item.seed.is_some(),"checks":item.spec.fields.len()})
    }).collect();
    json!({"items":rows})
}

pub(super) fn get<'a>(items: &'a [Item], id: &str) -> Result<&'a Item> {
    items
        .iter()
        .find(|i| i.id == id)
        .context("Workflow not found. Refresh the library.")
}

pub(super) fn change(dir: &Path, request: &Value) -> Result<Value> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("lock"))?;
    lock.try_lock().context("Library busy. Try again.")?;
    let mut items = read(dir)?;
    let deleting = request["op"] == "delete";
    let (id, revision) = if let Some(id) = request["id"].as_str() {
        let item = get(&items, id)?;
        ensure!(
            request["revision"].as_u64() == Some(item.revision),
            "Workflow changed. Reopen it before editing."
        );
        (
            id.to_owned(),
            item.revision.checked_add(1).context("Invalid revision")?,
        )
    } else {
        ensure!(
            !deleting && items.len() < CAPACITY,
            "Choose a workflow to remove first"
        );
        (CommandId::random().0.to_string(), 1)
    };
    items.retain(|item| item.id != id);
    if !deleting {
        let spec: Spec = serde_json::from_value(request["spec"].clone())?;
        spec.parameters()?;
        let seed: Option<Seed> = serde_json::from_value(request["seed"].clone())?;
        if let Some(link) = &seed
            && (!link
                .id
                .strip_prefix("saved-")
                .is_some_and(|s| s.parse::<u32>().is_ok())
                || link.created.parse::<u64>().is_err())
        {
            bail!("Select an existing saved UI");
        }
        items.insert(0, Item {
            id,
            revision,
            spec,
            seed,
        });
    }
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut file, &items)?;
    file.flush()?;
    file.as_file().sync_all()?;
    file.persist(dir.join("library.json"))?;
    Ok(list(&items))
}
