//! The rings of the user: one JSON file in the configuration folder of the app.

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, ErrorKind, Read, Write},
    path::PathBuf,
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::{
    jobs::Jobs,
    tools::{ErrorCode, Failure, Ring, Step, command_from},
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
    /// The saved rings. At the first start, the presets. This does not write: the first change saves them.
    pub fn list_rings(&self) -> Result<Vec<Ring>, ErrorCode> {
        let _turn = self.rings.lock().unwrap();
        Ok(self.load()?.0)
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
            let used: HashSet<_> = rings
                .iter()
                .filter(|other| other.id != ring.id)
                .map(|other| other.command.clone())
                .collect();
            if ring.command.is_empty() {
                ring.command = command_from(&ring.name, &used);
            } else if used.contains(&ring.command) {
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
        let (mut rings, damaged) = self.load()?;
        change(&mut rings)?;
        if damaged {
            self.keep_damaged()?;
        }
        self.store(&rings)
    }

    /// The damaged file stays for the user, with a name that no earlier file has.
    fn keep_damaged(&self) -> Result<(), ErrorCode> {
        let failure = Failure::new(ErrorCode::DamagedFile, "the file of the rings");
        self.log("ring", Some("load"), Some(&failure), Duration::ZERO);
        for number in 1..1000 {
            let name = match number {
                1 => "rings.damaged.json".to_owned(),
                _ => format!("rings.damaged-{number}.json"),
            };
            // A hard link and create_new fail if the name exists, so no earlier file is lost.
            // Some disks have no hard links: then a copy.
            let target = self.config_dir.join(name);
            let result = fs::hard_link(self.file(), &target).or_else(|error| match error.kind() {
                ErrorKind::AlreadyExists => Err(error),
                _ => {
                    let mut copy = File::create_new(&target)?;
                    io::copy(&mut File::open(self.file())?, &mut copy).map(|_| ())
                }
            });
            match result {
                Ok(()) => return Ok(()),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(_) => break,
            }
        }
        Err(ErrorCode::CannotWrite)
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

    /// The rings, and true if the file is damaged. A file of a newer version of the app is an error:
    /// this version must not change it.
    fn load(&self) -> Result<(Vec<Ring>, bool), ErrorCode> {
        let mut data = Vec::new();
        match File::open(self.file()) {
            Ok(file) => file.take(MAX_FILE_BYTES + 1).read_to_end(&mut data),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok((presets(), false)),
            Err(_) => return Err(ErrorCode::CannotWrite),
        }
        .map_err(|_| ErrorCode::CannotWrite)?;
        // A larger file can be of a newer version. This version does not change it.
        if data.len() as u64 > MAX_FILE_BYTES {
            let failure = Failure::new(ErrorCode::UnsupportedFile, "rings file too large");
            self.log("ring", Some("load"), Some(&failure), Duration::ZERO);
            return Err(failure.code);
        }
        let data = serde_json::from_slice::<serde_json::Value>(&data).ok();
        let version = data.as_ref().and_then(|data| data["version"].as_u64());
        if version.is_some_and(|version| version > VERSION.into()) {
            let failure = Failure::new(ErrorCode::UnsupportedFile, "rings of a newer version");
            self.log("ring", Some("load"), Some(&failure), Duration::ZERO);
            return Err(failure.code);
        }
        let saved = data.and_then(|data| serde_json::from_value::<Saved>(data).ok());
        let Some(saved) = saved.filter(|saved| saved.version == VERSION) else {
            return Ok((presets(), true));
        };
        // A person can change the file. A ring that is not valid does not go to the app,
        // and the next change keeps a backup of the file.
        let (mut ids, mut used) = (HashSet::new(), HashSet::new());
        let valid = |ring: &Ring| {
            valid_id(&ring.id)
                && ring.check().is_ok()
                && ids.insert(ring.id.clone())
                && (ring.command.is_empty() || used.insert(ring.command.clone()))
        };
        let mut saved = saved;
        // A file of an earlier build can have an option without effect. It goes, with a log line.
        let mut normalized = false;
        for step in saved.rings.iter_mut().flat_map(|ring| &mut ring.steps) {
            normalized |= step.normalize();
        }
        if normalized {
            let failure = Failure::new(ErrorCode::InvalidOption, "option without effect removed");
            self.log("ring", Some("load"), Some(&failure), Duration::ZERO);
        }
        let all = saved.rings.len();
        let mut rings: Vec<_> = saved
            .rings
            .into_iter()
            .filter(valid)
            .take(MAX_RINGS)
            .collect();
        let damaged = rings.len() != all;
        // A file of an earlier build: each command comes from its name.
        for ring in rings.iter_mut().filter(|ring| ring.command.is_empty()) {
            ring.command = command_from(&ring.name, &used);
            used.insert(ring.command.clone());
        }
        Ok((rings, damaged))
    }
}

/// The presets, with names in the language of the system. Their IDs do not change until the first change.
fn presets() -> Vec<Ring> {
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
    // A light PDF: compress with the level high. The other steps use the defaults.
    let rings = names.into_iter().zip(steps).enumerate();
    let mut used = HashSet::new();
    rings
        .map(|(number, (name, steps))| Ring {
            id: format!("preset{}", number + 1),
            command: {
                let command = command_from(name, &used);
                used.insert(command.clone());
                command
            },
            name: name.into(),
            steps: steps
                .map(|tool| Step {
                    tool: tool.into(),
                    options: match (number, tool) {
                        (1, "compress") => HashMap::from([("level".into(), "high".into())]),
                        _ => HashMap::new(),
                    },
                })
                .into(),
        })
        .collect()
}

impl Jobs {
    /// Writes a new file and then replaces the old one. Thus an interruption cannot damage the file.
    fn store(&self, rings: &[Ring]) -> Result<(), ErrorCode> {
        let data = serde_json::to_vec_pretty(&Saved {
            version: VERSION,
            rings: rings.to_vec(),
        })
        .map_err(|_| ErrorCode::Internal)?;
        if data.len() as u64 > MAX_FILE_BYTES {
            return Err(ErrorCode::InvalidOption);
        }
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
