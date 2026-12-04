//! Starts one worker process for each job. The app process never reads the content of a PDF.

use std::{
    collections::HashMap,
    env,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, ErrorKind, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::tools::{self, ErrorCode, Failure, FileInfo, Inspection, Job, Kind, Progress};

const CRASH: &str = "the worker stopped";
const MAX_LOG_BYTES: u64 = 256 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    /// The worker writes the new files into `folder`, with the names "0", "1"...
    Run {
        job: Job,
        folder: PathBuf,
    },
    Locked {
        paths: Vec<String>,
    },
    PageCount {
        path: String,
        password: Option<String>,
    },
    Preview {
        path: String,
        page: usize,
        password: Option<String>,
    },
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Progress(Progress),
    /// A long step starts: this number of seconds, plus the normal limit.
    MoreTime(u64),
    Done(Value),
    Error(Failure),
}

pub struct Jobs {
    /// The program that runs with `--worker`.
    exe: PathBuf,
    /// The tests use a different folder.
    pub log_dir: PathBuf,
    /// The time without progress before the app stops a worker.
    pub max_silence: Duration,
    stopped: AtomicBool,
    running: Mutex<HashMap<String, Sender<Reply>>>,
    previews: [Mutex<()>; 4],
}

/// Deletes the folder in all cases, also after an error.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Jobs {
    pub fn new(exe: PathBuf) -> Self {
        Self {
            exe,
            log_dir: log_dir(),
            max_silence: Duration::from_secs(300),
            stopped: AtomicBool::new(false),
            running: Mutex::default(),
            previews: Default::default(),
        }
    }

    pub fn inspect(&self, paths: Vec<String>) -> Result<Inspection, ErrorCode> {
        if paths.len() > tools::MAX_FILES {
            return Err(ErrorCode::UnsupportedFile);
        }
        let mut files: Vec<_> = paths
            .into_iter()
            .map(|path| FileInfo {
                kind: tools::kind(Path::new(&path)),
                path,
                locked: false,
            })
            .collect();
        let mut pdfs: Vec<_> = files
            .iter_mut()
            .filter(|file| file.kind == Kind::Pdf)
            .collect();
        if !pdfs.is_empty() {
            let paths = pdfs.iter().map(|file| file.path.clone()).collect();
            // After an error the files are not "locked". run() then gives the exact error.
            let locked: Vec<bool> = self
                .ask("inspect", Request::Locked { paths })
                .unwrap_or_default();
            for (file, locked) in pdfs.iter_mut().zip(locked) {
                file.locked = locked;
            }
        }
        Ok(Inspection {
            tools: tools::fitting(&files),
            files,
        })
    }

    pub fn page_count(&self, path: String, password: Option<String>) -> Result<usize, ErrorCode> {
        tools::check_file(&path, &[Kind::Pdf])?;
        tools::check_password(password.as_deref())?;
        self.ask("page_count", Request::PageCount { path, password })
    }

    pub fn preview(
        &self,
        path: String,
        page: usize,
        password: Option<String>,
    ) -> Result<Vec<u8>, ErrorCode> {
        tools::check_file(&path, &[Kind::Pdf])?;
        tools::check_password(password.as_deref())?;
        // A grid of pages asks for many previews together. A maximum of 4 workers run.
        let _turn = self.previews[page % 4].lock();
        self.ask(
            "preview",
            Request::Preview {
                path,
                page,
                password,
            },
        )
    }

    pub fn cancel(&self, id: &str) {
        if let Some(worker) = self.running.lock().unwrap().get(id) {
            let _ = worker.send(Reply::Error(ErrorCode::Cancelled.into()));
        }
    }

    /// The app stops: cancels all the jobs and waits until their temporary files do not exist.
    pub fn stop(&self) {
        {
            let running = self.running.lock().unwrap();
            self.stopped.store(true, Ordering::Relaxed);
            for worker in running.values() {
                let _ = worker.send(Reply::Error(ErrorCode::Cancelled.into()));
            }
        }
        for _ in 0..500 {
            if self.running.lock().unwrap().is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn run(&self, job: Job, progress: impl Fn(Progress)) -> Result<Vec<PathBuf>, ErrorCode> {
        let start = Instant::now();
        let tool = tools::find(&job.tool).map(|tool| tool.id);
        let id = job.id.clone();
        let (sender, replies) = channel();
        {
            let mut running = self.running.lock().unwrap();
            if self.stopped.load(Ordering::Relaxed) {
                return Err(ErrorCode::Cancelled);
            }
            if running.contains_key(&id) {
                let failure = Failure::new(ErrorCode::InvalidOption, "the job ID is in use");
                self.log(tool, Some(&failure), start.elapsed());
                return Err(failure.code);
            }
            running.insert(id.clone(), sender.clone());
        }
        let result = self.run_files(job, sender, replies, progress);
        self.log(tool, result.as_ref().err(), start.elapsed());
        self.running.lock().unwrap().remove(&id);
        result.map_err(|failure| failure.code)
    }

    fn run_files(
        &self,
        job: Job,
        sender: Sender<Reply>,
        replies: Receiver<Reply>,
        progress: impl Fn(Progress),
    ) -> Result<Vec<PathBuf>, Failure> {
        job.validate()
            .map_err(|code| Failure::new(code, "input check"))?;
        #[cfg(unix)]
        let inputs = job.inputs.clone();
        let target = match &job.output_dir {
            Some(folder) => PathBuf::from(folder),
            None => Path::new(&job.inputs[0])
                .parent()
                .ok_or(ErrorCode::CannotWrite)?
                .to_owned(),
        };
        let now = SystemTime::UNIX_EPOCH
            .elapsed()
            .unwrap_or_default()
            .as_nanos();
        let folder = target.join(format!(".ringus-{}-{now}", std::process::id()));
        #[cfg_attr(windows, allow(unused_mut))]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&folder)?;
        let folder = TempDir(folder);

        let request = Request::Run {
            job,
            folder: folder.0.clone(),
        };
        let names: Vec<String> = self.call(request, sender, replies, progress)?;
        let mut files = Vec::new();
        for (index, name) in names.iter().enumerate() {
            let file = folder.0.join(index.to_string());
            #[cfg(unix)]
            restrict(&file, &inputs);
            match place(&file, &target, name) {
                Ok(file) => files.push(file),
                Err(error) => {
                    for file in files {
                        let _ = fs::remove_file(file);
                    }
                    return Err(error.into());
                }
            }
        }
        Ok(files)
    }

    fn ask<T: DeserializeOwned>(&self, tool: &str, request: Request) -> Result<T, ErrorCode> {
        let start = Instant::now();
        let (sender, replies) = channel();
        self.call(request, sender, replies, |_| {})
            .map_err(|failure: Failure| {
                // The window then asks for the password, so this is not an error.
                if !matches!(
                    failure.code,
                    ErrorCode::PasswordRequired | ErrorCode::WrongPassword
                ) {
                    self.log(Some(tool), Some(&failure), start.elapsed());
                }
                failure.code
            })
    }

    fn call<T: DeserializeOwned>(
        &self,
        request: Request,
        sender: Sender<Reply>,
        replies: Receiver<Reply>,
        progress: impl Fn(Progress),
    ) -> Result<T, Failure> {
        let mut command = Command::new(&self.exe);
        command
            .arg("--worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // Ctrl+C in a terminal stops only the app. Then the worker deletes its files.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        // CREATE_NO_WINDOW and CREATE_NEW_PROCESS_GROUP
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0200);
        let mut worker = command.spawn().map_err(|error| {
            Failure::new(ErrorCode::Internal, format!("start: {:?}", error.kind()))
        })?;

        // The worker stops when this pipe closes. Thus it also stops when the app stops.
        let mut stdin = worker.stdin.take().unwrap();
        let stdout = worker.stdout.take().unwrap();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(reply) = serde_json::from_str(&line) {
                    let _ = sender.send(reply);
                }
            }
            // The worker stopped without a result: the file made MuPDF crash.
            let _ = sender.send(Reply::Error(Failure::new(ErrorCode::DamagedFile, CRASH)));
        });

        // If this fails, the worker stopped. The thread above reports it.
        let _ = serde_json::to_writer(&mut stdin, &request);
        let _ = stdin.write_all(b"\n");
        let mut limit = self.max_silence;
        let mut result = loop {
            match replies.recv_timeout(limit) {
                Ok(Reply::Progress(step)) => progress(step),
                Ok(Reply::MoreTime(seconds)) => {
                    limit = self.max_silence + Duration::from_secs(seconds)
                }
                Ok(Reply::Done(value)) => {
                    break serde_json::from_value(value)
                        .map_err(|_| Failure::new(ErrorCode::Internal, "reply"));
                }
                Ok(Reply::Error(failure)) => break Err(failure),
                Err(_) => break Err(Failure::new(ErrorCode::Internal, "timeout")),
            }
        };
        if result.is_err() {
            // The worker deletes its files and stops the program that it started.
            drop(stdin);
            for _ in 0..100 {
                if !matches!(worker.try_wait(), Ok(None)) {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
        }
        let _ = worker.kill();
        let status = worker.wait();
        if let (Err(failure), Ok(status)) = (&mut result, status)
            && failure.cause == CRASH
        {
            failure.cause = format!("{CRASH}: {status}");
        }
        result
    }

    /// One JSON line for each job, without names, content and passwords.
    fn log(&self, tool: Option<&str>, error: Option<&Failure>, duration: Duration) {
        let file = self.log_dir.join("jobs.log");
        if fs::metadata(&file).is_ok_and(|log| log.len() > MAX_LOG_BYTES) {
            let _ = fs::rename(&file, self.log_dir.join("jobs.old.log"));
        }
        let line = json!({
            "timestamp": SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs(),
            "level": if error.is_some() { "error" } else { "info" },
            "event": "job",
            "tool": tool,
            "result": if error.is_some() { "error" } else { "ok" },
            "reason": error.map(|error| error.code),
            "cause": error.map(|error| &error.cause),
            "duration_ms": duration.as_millis() as u64,
        });
        let _ = fs::create_dir_all(&self.log_dir);
        if let Ok(mut log) = OpenOptions::new().create(true).append(true).open(file) {
            let _ = log.write_all(format!("{line}\n").as_bytes());
        }
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        Self::new(ErrorCode::CannotWrite, format!("{:?}", error.kind()))
    }
}

/// If an input is not public, then only the user can read the result. The group bits can be the mask of an ACL.
#[cfg(unix)]
fn restrict(file: &Path, inputs: &[String]) {
    use std::os::unix::fs::PermissionsExt;
    let public =
        |input| fs::metadata(input).is_ok_and(|file| file.permissions().mode() & 0o44 == 0o44);
    if !inputs.iter().all(public) {
        // Some disks, such as a USB stick, have no permissions.
        let _ = fs::set_permissions(file, fs::Permissions::from_mode(0o600));
    }
}

/// The folder that Tauri also uses. The command line does not start Tauri.
fn log_dir() -> PathBuf {
    let home = env::home_dir().unwrap_or_default();
    let variable =
        |name, default: &str| env::var_os(name).map_or(home.join(default), PathBuf::from);
    const ID: &str = "io.github.chareca.ringus";
    if cfg!(target_os = "macos") {
        home.join("Library/Logs").join(ID)
    } else if cfg!(windows) {
        variable("LOCALAPPDATA", "AppData/Local")
            .join(ID)
            .join("logs")
    } else {
        variable("XDG_DATA_HOME", ".local/share")
            .join(ID)
            .join("logs")
    }
}

/// Moves the file into the folder. If the name exists, it adds " (2)", " (3)"...
fn place(from: &Path, folder: &Path, name: &str) -> std::io::Result<PathBuf> {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    let mut target = folder.join(name);
    for number in 2.. {
        // The empty file reserves the name, because a rename replaces a file that exists.
        match File::create_new(&target) {
            Ok(_) => break,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                target = folder.join(format!("{stem} ({number}).{extension}"));
            }
            Err(error) => return Err(error),
        }
    }
    fs::rename(from, &target).inspect_err(|_| {
        let _ = fs::remove_file(&target);
    })?;
    Ok(target)
}
