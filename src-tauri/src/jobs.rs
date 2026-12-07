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

const ID: &str = "io.github.chareca.ringus";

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
    /// The folder of the rings.
    pub config_dir: PathBuf,
    /// One change of the rings at a time.
    pub(crate) rings: Mutex<()>,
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
            config_dir: config_dir(),
            rings: Mutex::default(),
            max_silence: Duration::from_secs(300),
            stopped: AtomicBool::new(false),
            running: Mutex::default(),
            previews: Default::default(),
        }
    }

    pub fn inspect(&self, paths: Vec<String>) -> Result<Inspection, ErrorCode> {
        let files = self.files(paths)?;
        // Without the rings, the tools still work. One read of the rings: the check and the definitions agree.
        let rings = self.list_rings().unwrap_or_default().into_iter();
        let rings = rings.filter(|ring| tools::ring_fits(&files, ring));
        Ok(Inspection {
            tools: tools::fitting(&files),
            rings: rings.collect(),
            files,
        })
    }

    /// The tools that can follow these steps for these files.
    pub fn next_tools(
        &self,
        paths: Vec<String>,
        steps: Vec<String>,
    ) -> Result<Vec<&'static str>, ErrorCode> {
        // Without paths, the worker does not start.
        let files = if paths.is_empty() {
            Vec::new()
        } else {
            self.files(paths)?
        };
        tools::next_tools(&files, &steps).ok_or(ErrorCode::InvalidOption)
    }

    fn files(&self, paths: Vec<String>) -> Result<Vec<FileInfo>, ErrorCode> {
        if paths.len() > tools::MAX_FILES {
            return Err(ErrorCode::UnsupportedFile);
        }
        let mut files: Vec<_> = paths
            .into_iter()
            .map(|path| {
                let kind = tools::kind(Path::new(&path));
                FileInfo {
                    other_image: kind == Kind::Image && !tools::cleanable(Path::new(&path)),
                    kind,
                    path,
                    locked: false,
                    restricted: false,
                    no_copy: false,
                }
            })
            .collect();
        let mut pdfs: Vec<_> = files
            .iter_mut()
            .filter(|file| file.kind == Kind::Pdf)
            .collect();
        if !pdfs.is_empty() {
            let paths = pdfs.iter().map(|file| file.path.clone()).collect();
            // After an error the files are not "locked". run() then gives the exact error.
            let states: Vec<(bool, bool, bool)> = self
                .ask("inspect", Request::Locked { paths })
                .unwrap_or_default();
            for (file, (locked, restricted, no_copy)) in pdfs.iter_mut().zip(states) {
                (file.locked, file.restricted, file.no_copy) = (locked, restricted, no_copy);
            }
        }
        Ok(files)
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
        // An image has one page: its preview is a thumbnail in the list of the files.
        tools::check_file(&path, &[Kind::Pdf, Kind::Image])?;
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
        // Only the IDs of the table go to the log.
        let known = |tool: &str| tools::find(tool).map_or("unknown", |tool| tool.id);
        let tools = job
            .tools()
            .into_iter()
            .map(known)
            .collect::<Vec<_>>()
            .join("+");
        let tool = Some(tools.as_str());
        let id = job.id.clone();
        let (sender, replies) = channel();
        {
            let mut running = self.running.lock().unwrap();
            if self.stopped.load(Ordering::Relaxed) {
                return Err(ErrorCode::Cancelled);
            }
            if running.contains_key(&id) {
                let failure = Failure::new(ErrorCode::InvalidOption, "the job ID is in use");
                self.log("job", tool, Some(&failure), start.elapsed());
                return Err(failure.code);
            }
            running.insert(id.clone(), sender.clone());
        }
        // true: a job of a ring (its steps were the current steps of the ring, or the job stopped).
        let ring = job.ring.is_some();
        let result = self.run_files(job, sender, replies, progress);
        let mut line = log_line("job", tool, result.as_ref().err(), start.elapsed());
        line["ring"] = json!(ring);
        self.write_log(line);
        self.running.lock().unwrap().remove(&id);
        result.map_err(|failure| failure.code)
    }

    /// A job of a ring has the current steps of the ring, also when a screen shows an old version. A deleted
    /// ring, or a ring that the app cannot read, also stops the job (fail closed).
    fn check_ring(&self, id: &str, job: &Job) -> Result<(), Failure> {
        // ponytail: one read of rings.json for each job (a ring without a join on many files reads it many
        // times, under the mutex of the rings); fine for files of at most 1 MiB.
        let steps = job.chain();
        let (rings, unreadable) = match self.list_rings() {
            Ok(rings) => (rings, None),
            Err(code) => (Vec::new(), Some(code)),
        };
        let ring = rings.iter().find(|ring| ring.id == id);
        let same = ring.is_some_and(|ring| {
            ring.steps.len() == steps.len()
                && ring
                    .steps
                    .iter()
                    .zip(&steps)
                    .all(|(one, two)| one.same_as(two))
        });
        if same {
            return Ok(());
        }
        self.write_log(json!({
            "timestamp": SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs(),
            "level": "warn",
            "event": "ring_changed",
            "result": "denied",
            // The frontend sends the ID: only a known ID goes to the log.
            "ring": ring.map_or("unknown", |ring| ring.id.as_str()),
            "cause": match (unreadable, ring) {
                (Some(_), _) => "unreadable",
                (None, None) => "missing",
                (None, Some(_)) => "different",
            },
            "error": unreadable,
            "job": job.id,
        }));
        Err(Failure::new(ErrorCode::RingChanged, "ring changed"))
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
        if let Some(ring) = &job.ring {
            self.check_ring(ring, &job)?;
        }
        #[cfg(unix)]
        let originals = job.inputs.clone();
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

        // The worker writes the files "0", "1"... into the folder, and deletes the folder if the app stops.
        // Each file then goes into a folder of its own, with its name, for the next step.
        let steps = job.steps();
        let total = steps.len();
        let (mut inputs, mut names) = (Vec::new(), Vec::<String>::new());
        for (number, mut step) in steps.into_iter().enumerate() {
            let place = &folder.0;
            let in_step = |failure: Failure| match total {
                1 => failure,
                _ => Failure::new(
                    failure.code,
                    format!("step {}: {}", number + 1, failure.cause),
                ),
            };
            // The files of the previous step. They are not necessary after this step.
            let consumed = inputs.clone();
            if number > 0 {
                step.inputs = inputs;
                step.validate()
                    .map_err(|code| in_step(Failure::new(code, "input check")))?;
            }
            let (tool, id) = (step.tool.clone(), step.id.clone());
            let progress = |part: Progress| {
                // The decision of the worker, without names: pdf_to_image ignores "no copy".
                if let Some(notice) = part.notice {
                    self.write_log(json!({
                        "timestamp": SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs(),
                        "level": "info",
                        "event": "notice",
                        "tool": tool,
                        "notice": notice,
                        "job": id,
                    }));
                }
                progress(match total {
                    1 => part,
                    _ => Progress {
                        done: number * 1000 + part.done * 1000 / part.total.max(1),
                        total: total * 1000,
                        notice: part.notice,
                    },
                })
            };
            let request = Request::Run {
                job: step,
                folder: place.clone(),
            };
            names = self
                .call(request, sender.clone(), &replies, progress)
                .map_err(in_step)?;
            for file in consumed {
                if let Some(folder) = Path::new(&file).parent() {
                    let _ = fs::remove_dir_all(folder);
                }
            }
            inputs = Vec::new();
            for (index, name) in names.iter().enumerate() {
                let named = place.join(format!("{number}-{index}"));
                fs::create_dir(&named)?;
                let file = named.join(name);
                fs::rename(place.join(index.to_string()), &file)?;
                inputs.push(
                    file.into_os_string()
                        .into_string()
                        .map_err(|_| ErrorCode::CannotWrite)?,
                );
            }
        }
        let mut files = Vec::new();
        for (file, name) in inputs.iter().zip(&names) {
            let file = Path::new(file);
            #[cfg(unix)]
            restrict(file, &originals);
            match place(file, &target, name) {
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
        self.call(request, sender, &replies, |_| {})
            .map_err(|failure: Failure| {
                // The window then asks for the password, so this is not an error.
                if !matches!(
                    failure.code,
                    ErrorCode::PasswordRequired | ErrorCode::WrongPassword
                ) {
                    self.log("job", Some(tool), Some(&failure), start.elapsed());
                }
                failure.code
            })
    }

    fn call<T: DeserializeOwned>(
        &self,
        request: Request,
        sender: Sender<Reply>,
        replies: &Receiver<Reply>,
        progress: impl Fn(Progress),
    ) -> Result<T, Failure> {
        // A cancel can wait in the channel: it came after the result of the previous step of a chain.
        let queued = || match replies.try_recv() {
            Ok(Reply::Error(failure)) => Err(failure),
            // Nothing comes after the result of a worker. A reply here is an error in this code.
            Ok(_) => Err(Failure::new(ErrorCode::Internal, "reply after the result")),
            Err(std::sync::mpsc::TryRecvError::Empty) => Ok(()),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err(Failure::new(ErrorCode::Internal, "channel"))
            }
        };
        queued()?;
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

        if let Err(failure) = queued() {
            let _ = worker.kill();
            let _ = worker.wait();
            return Err(failure);
        }
        // The worker stops when this pipe closes. Thus it also stops when the app stops.
        let mut stdin = worker.stdin.take().unwrap();
        let stdout = worker.stdout.take().unwrap();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(reply) = serde_json::from_str::<Reply>(&line) {
                    // The next step of a chain uses the same channel, so nothing comes after the result.
                    let last = matches!(reply, Reply::Done(_) | Reply::Error(_));
                    let _ = sender.send(reply);
                    if last {
                        return;
                    }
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

    /// A debug line with values that are not personal, for example coordinates.
    pub fn log_details(&self, event: &str, details: Value) {
        self.write_log(json!({
            "timestamp": SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs(),
            "level": "debug",
            "event": event,
            "details": details,
        }));
    }

    /// One JSON line for each job, without names, content and passwords.
    pub(crate) fn log(
        &self,
        event: &str,
        tool: Option<&str>,
        error: Option<&Failure>,
        duration: Duration,
    ) {
        self.write_log(log_line(event, tool, error, duration));
    }

    fn write_log(&self, line: Value) {
        let file = self.log_dir.join("jobs.log");
        if fs::metadata(&file).is_ok_and(|log| log.len() > MAX_LOG_BYTES) {
            let _ = fs::rename(&file, self.log_dir.join("jobs.old.log"));
        }
        let _ = fs::create_dir_all(&self.log_dir);
        if let Ok(mut log) = OpenOptions::new().create(true).append(true).open(file) {
            let _ = log.write_all(format!("{line}\n").as_bytes());
        }
    }
}

/// One JSON line for each job, without names, content and passwords.
fn log_line(event: &str, tool: Option<&str>, error: Option<&Failure>, duration: Duration) -> Value {
    json!({
        "timestamp": SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs(),
        "level": if error.is_some() { "error" } else { "info" },
        "event": event,
        "tool": tool,
        "result": if error.is_some() { "error" } else { "ok" },
        "reason": error.map(|error| error.code),
        "cause": error.map(|error| &error.cause),
        "duration_ms": duration.as_millis() as u64,
    })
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

/// A folder of the user, from an environment variable or from the home folder.
fn variable(name: &str, default: &str) -> PathBuf {
    let home = env::home_dir().unwrap_or_default();
    env::var_os(name).map_or(home.join(default), PathBuf::from)
}

/// The configuration folder that Tauri also uses (app_config_dir).
fn config_dir() -> PathBuf {
    let home = env::home_dir().unwrap_or_default();
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support").join(ID)
    } else if cfg!(windows) {
        variable("APPDATA", "AppData/Roaming").join(ID)
    } else {
        variable("XDG_CONFIG_HOME", ".config").join(ID)
    }
}

/// The folder that Tauri also uses. The command line does not start Tauri.
fn log_dir() -> PathBuf {
    let home = env::home_dir().unwrap_or_default();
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

/// A cancel that waits in the channel stops the next step before its worker starts. The program does not
/// exist, so a start would give another error.
#[test]
fn a_queued_cancel_stops_before_the_worker() {
    let jobs = Jobs::new(PathBuf::from("/nonexistent/ringus-worker"));
    let (sender, replies) = channel();
    sender
        .send(Reply::Error(ErrorCode::Cancelled.into()))
        .unwrap();
    let request = Request::Locked { paths: Vec::new() };
    let result: Result<Vec<bool>, Failure> = jobs.call(request, sender.clone(), &replies, |_| {});
    assert_eq!(
        result.map_err(|failure| failure.code),
        Err(ErrorCode::Cancelled)
    );
    // Without a cancel, the start fails.
    let request = Request::Locked { paths: Vec::new() };
    let result: Result<Vec<bool>, Failure> = jobs.call(request, sender, &replies, |_| {});
    assert_eq!(
        result.map_err(|failure| failure.cause),
        Err("start: NotFound".to_owned())
    );
}
