//! The rings of the user: one JSON file in the configuration folder of the app.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{ErrorKind, Write},
    path::PathBuf,
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::{
    jobs::Jobs,
    tools::{ErrorCode, Failure, Ring, Step},
};

const VERSION: u32 = 1;
pub const MAX_RINGS: usize = 100;
const MAX_FILE_BYTES: u64 = 1 << 20;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    version: u32,
    rings: Vec<Ring>,
}

// ponytail: the lock is only for this process. The app and the command line can change the file at the same time,
// and then the last change stays. Use a file lock if that becomes a problem.
impl Jobs {
    /// The saved rings. At the first start, the presets.
    pub fn list_rings(&self) -> Result<Vec<Ring>, ErrorCode> {
        let _turn = self.rings.lock().unwrap();
        self.load()
    }

    /// A new ring has the ID "". The result has its ID.
    pub fn save_ring(&self, mut ring: Ring) -> Result<Ring, ErrorCode> {
        ring.name = ring.name.trim().to_owned();
        let result = self.change(|rings| {
            ring.check()?;
            let same = |other: &Ring| {
                other.id != ring.id && other.name.to_lowercase() == ring.name.to_lowercase()
            };
            if rings.iter().any(same) {
                return Err(ErrorCode::InvalidOption);
            }
            if ring.id.is_empty() {
                if rings.len() >= MAX_RINGS {
                    return Err(ErrorCode::InvalidOption);
                }
                ring.id = new_id()?;
                rings.push(ring.clone());
            } else {
                let old = rings.iter_mut().find(|old| old.id == ring.id);
                *old.ok_or(ErrorCode::InvalidOption)? = ring.clone();
            }
            Ok(())
        });
        self.log_ring("save", result)?;
        Ok(ring)
    }

    pub fn delete_ring(&self, id: &str) -> Result<(), ErrorCode> {
        let result = self.change(|rings| {
            rings.retain(|ring| ring.id != id);
            Ok(())
        });
        self.log_ring("delete", result)
    }

    fn change(
        &self,
        change: impl FnOnce(&mut Vec<Ring>) -> Result<(), ErrorCode>,
    ) -> Result<(), ErrorCode> {
        let _turn = self.rings.lock().unwrap();
        let mut rings = self.load()?;
        change(&mut rings)?;
        self.store(&rings)
    }

    /// The log does not get the names of the rings.
    fn log_ring(&self, action: &str, result: Result<(), ErrorCode>) -> Result<(), ErrorCode> {
        let failure = result.err().map(|code| Failure::new(code, action));
        self.log("ring", Some(action), failure.as_ref(), Duration::ZERO);
        result
    }

    fn file(&self) -> PathBuf {
        self.config_dir.join("rings.json")
    }

    fn load(&self) -> Result<Vec<Ring>, ErrorCode> {
        let file = self.file();
        let size = match fs::metadata(&file) {
            Ok(file) => file.len(),
            Err(error) if error.kind() == ErrorKind::NotFound => return self.presets(),
            Err(_) => return Err(ErrorCode::CannotWrite),
        };
        let saved = (size <= MAX_FILE_BYTES)
            .then(|| fs::read(&file).ok())
            .flatten()
            .and_then(|data| serde_json::from_slice::<Saved>(&data).ok())
            .filter(|saved| saved.version == VERSION);
        let Some(saved) = saved else {
            // A damaged file, or a file of a newer version of the app. It stays for the user, and the presets come back.
            let failure = Failure::new(ErrorCode::DamagedFile, "the file of the rings");
            self.log("ring", Some("load"), Some(&failure), Duration::ZERO);
            fs::rename(&file, self.config_dir.join("rings.damaged.json"))
                .map_err(|_| ErrorCode::CannotWrite)?;
            return self.presets();
        };
        // A person can change the file. A ring that is not valid does not go to the app.
        let valid = |ring: &Ring| valid_id(&ring.id) && ring.check().is_ok();
        let rings = saved.rings.into_iter().filter(valid);
        Ok(rings.take(MAX_RINGS).collect())
    }

    /// Saves the presets, with names in the language of the system.
    fn presets(&self) -> Result<Vec<Ring>, ErrorCode> {
        let spanish = sys_locale::get_locale().is_some_and(|locale| locale.starts_with("es"));
        let names = if spanish {
            [
                "Listo para mandar",
                "Fotos a PDF liviano",
                "Compartir sin rastros",
                "Confidencial",
            ]
        } else {
            [
                "Ready to send",
                "Photos to a light PDF",
                "Share without traces",
                "Confidential",
            ]
        };
        let steps = [
            ["merge", "compress"],
            ["image_to_pdf", "compress"],
            ["clean", "compress"],
            ["clean", "protect"],
        ];
        let mut rings = Vec::new();
        for (name, steps) in names.into_iter().zip(steps) {
            let steps = steps.map(|tool| Step {
                tool: tool.into(),
                options: HashMap::new(),
            });
            rings.push(Ring {
                id: new_id()?,
                name: name.into(),
                steps: steps.into(),
            });
        }
        self.store(&rings)?;
        Ok(rings)
    }

    /// Writes a new file and then replaces the old one. Thus an interruption cannot damage the file.
    fn store(&self, rings: &[Ring]) -> Result<(), ErrorCode> {
        let data = serde_json::to_vec_pretty(&Saved {
            version: VERSION,
            rings: rings.to_vec(),
        })
        .map_err(|_| ErrorCode::Internal)?;
        let new = self
            .config_dir
            .join(format!("rings.{}.new", std::process::id()));
        let write = || {
            fs::create_dir_all(&self.config_dir)?;
            let mut file = File::create(&new)?;
            file.write_all(&data)?;
            file.sync_all()?;
            fs::rename(&new, self.file())
        };
        write().map_err(|_| {
            let _ = fs::remove_file(&new);
            ErrorCode::CannotWrite
        })
    }
}

fn new_id() -> Result<String, ErrorCode> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| ErrorCode::Internal)?;
    Ok(format!("{:032x}", u128::from_ne_bytes(bytes)))
}

fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}
