//! The command line. It uses the same table and the same jobs as the windows.

use std::{
    collections::HashMap,
    io::{self, IsTerminal, Write},
    path::PathBuf,
    process::ExitCode,
};

use serde_json::json;

use crate::{
    jobs::Jobs,
    tools::{self, ErrorCode, Job, TOOLS, Tool},
};

#[derive(Default)]
struct Args {
    command: String,
    files: Vec<String>,
    options: HashMap<String, String>,
    folder: Option<String>,
    json: bool,
    password_stdin: bool,
}

/// Exit codes: 0 is correct, 1 is an error in the job, 2 is an incorrect command.
pub fn main(args: Vec<std::ffi::OsString>, jobs: &Jobs) -> ExitCode {
    #[cfg(windows)]
    windows::attach_console();
    let args = match parse(args) {
        Ok(Some(args)) => args,
        Ok(None) => {
            print(&help());
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("{message}\nRun `ringus --help`.");
            return ExitCode::from(2);
        }
    };
    let code = match run(&args, jobs) {
        Ok(output) => {
            print(&output);
            return ExitCode::SUCCESS;
        }
        Err(code) => code,
    };
    if args.json {
        eprintln!("{}", json!({ "error": code }));
    } else {
        eprintln!("Error: {}", message(code));
    }
    ExitCode::FAILURE
}

/// println! stops with a panic when the reader closes the pipe, for example `head`.
fn print(text: &str) {
    let _ = writeln!(io::stdout(), "{}", text.trim_end());
}

/// None: the user asks for the help.
fn parse(args: Vec<std::ffi::OsString>) -> Result<Option<Args>, String> {
    let mut result = Args::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let arg = arg
            .into_string()
            .map_err(|_| "An argument is not valid Unicode.")?;
        let mut value = || {
            let value = args.next().and_then(|value| value.into_string().ok());
            value.ok_or(format!("{arg} needs a value."))
        };
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--json" => result.json = true,
            "--password-stdin" => result.password_stdin = true,
            "-o" => result.folder = Some(absolute(&value()?)?),
            _ if arg.starts_with("--") => {
                let id = &arg[2..];
                let option = tools::find(&result.command)
                    .and_then(|tool| tool.options.iter().find(|option| option.id == id))
                    .filter(|option| option.kind != "password")
                    .ok_or(format!("The option {arg} does not exist here."))?;
                result.options.insert(option.id.into(), value()?);
            }
            _ if arg.starts_with('-') => return Err(format!("The option {arg} does not exist.")),
            _ if result.command.is_empty() => {
                if !["tools", "inspect"].contains(&arg.as_str()) && tools::find(&arg).is_none() {
                    return Err(format!("The tool \"{arg}\" does not exist."));
                }
                result.command = arg;
            }
            _ => result.files.push(absolute(&arg)?),
        }
    }
    if result.command.is_empty() {
        return Err("Write the name of a tool.".into());
    }
    if result.command != "tools" && result.files.is_empty() {
        return Err("Write the name of a file.".into());
    }
    Ok(Some(result))
}

fn absolute(path: &str) -> Result<String, String> {
    let path = std::path::absolute(path)
        .ok()
        .and_then(|path| path.into_os_string().into_string().ok());
    path.ok_or("A path is not correct.".into())
}

fn run(args: &Args, jobs: &Jobs) -> Result<String, ErrorCode> {
    let Some(tool) = tools::find(&args.command) else {
        if args.command == "tools" {
            return Ok(if args.json {
                json!(TOOLS).to_string()
            } else {
                list()
            });
        }
        let found = jobs.inspect(args.files.clone())?;
        if args.json {
            return Ok(json!(found).to_string());
        }
        let line = |file: &tools::FileInfo| {
            let locked = if file.locked { "\tlocked" } else { "" };
            format!(
                "{}\t{}{locked}\n",
                file.path,
                json!(file.kind).as_str().unwrap_or_default()
            )
        };
        return Ok(found.files.iter().map(line).collect::<String>()
            + "tools\t"
            + &found.tools.join(" "));
    };

    let mut job = Job {
        id: String::new(),
        tool: args.command.clone(),
        inputs: args.files.clone(),
        options: args.options.clone(),
        password: None,
        output_dir: args.folder.clone(),
    };
    if let Some(option) = tool.options.iter().find(|option| option.kind == "password") {
        job.options.insert(
            option.id.into(),
            new_password(|question| password(args, question), args.password_stdin)?,
        );
    } else if args.password_stdin {
        job.password = Some(password(args, "")?);
    }
    let start = |job: Job| {
        let visible = io::stderr().is_terminal() && !args.json;
        let result = jobs.run(job, |step| {
            if visible {
                eprint!("\r{} %", step.done * 100 / step.total.max(1));
            }
        });
        if visible {
            eprint!("\r     \r");
        }
        result
    };
    let mut result = start(job.clone());
    if matches!(result, Err(ErrorCode::PasswordRequired)) && io::stdin().is_terminal() {
        job.password = Some(password(args, "Password of the file: ")?);
        result = start(job);
    }
    let files = result?;
    Ok(if args.json {
        json!({ "files": files }).to_string()
    } else {
        files
            .iter()
            .map(|file: &PathBuf| format!("{}\n", file.display()))
            .collect()
    })
}

/// A password is never an argument, because other users of the computer can see the arguments.
fn password(args: &Args, question: &str) -> Result<String, ErrorCode> {
    let mut line = String::new();
    if args.password_stdin {
        io::stdin()
            .read_line(&mut line)
            .map_err(|_| ErrorCode::PasswordRequired)?;
    } else if io::stdin().is_terminal() {
        eprint!("{question}");
        line = read_hidden().map_err(|_| ErrorCode::PasswordRequired)?;
        eprintln!();
    }
    let line = line.trim_end_matches(['\r', '\n']);
    if line.is_empty() {
        Err(ErrorCode::PasswordRequired)
    } else {
        Ok(line.into())
    }
}

/// An error in a hidden password locks the new file, so ask for it two times.
fn new_password(
    mut ask: impl FnMut(&str) -> Result<String, ErrorCode>,
    once: bool,
) -> Result<String, ErrorCode> {
    loop {
        let password = ask("New password: ")?;
        if once || password == ask("Repeat the new password: ")? {
            return Ok(password);
        }
        eprintln!("The passwords are different.");
    }
}

#[test]
fn a_new_password_needs_two_equal_answers() {
    let mut answers = ["a", "b", "c", "c", "d"].into_iter();
    assert_eq!(
        new_password(|_| Ok(answers.next().unwrap().into()), false),
        Ok("c".into())
    );
    assert_eq!(
        new_password(|_| Ok(answers.next().unwrap().into()), true),
        Ok("d".into())
    );
}

/// The shell shows the text again also after Ctrl+C.
#[cfg(unix)]
fn read_hidden() -> io::Result<String> {
    let script = "trap 'stty echo' EXIT; trap 'exit 1' INT TERM; stty -echo; IFS= read -r line; printf %s \"$line\"";
    let mut command = std::process::Command::new("/bin/sh");
    let output = command
        .args(["-c", script])
        .stdin(std::process::Stdio::inherit())
        .output()?;
    String::from_utf8(output.stdout).map_err(io::Error::other)
}

#[cfg(windows)]
use windows::read_hidden;

#[cfg(windows)]
mod windows {
    use std::{ffi::c_void, io};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process: u32) -> i32;
        fn GetStdHandle(id: u32) -> *mut c_void;
        fn GetConsoleMode(handle: *mut c_void, mode: *mut u32) -> i32;
        fn SetConsoleMode(handle: *mut c_void, mode: u32) -> i32;
    }

    /// An app with windows has no console. This uses the console of the program that started it.
    pub fn attach_console() {
        // SAFETY: the function has no conditions. It fails if there is no console.
        unsafe { AttachConsole(u32::MAX) };
    }

    pub fn read_hidden() -> io::Result<String> {
        const STD_INPUT: u32 = -10_i32 as u32;
        const ECHO: u32 = 4;
        let mut line = String::new();
        let mut mode = 0;
        // SAFETY: the handle comes from the system and `mode` is valid for the full call.
        unsafe {
            let input = GetStdHandle(STD_INPUT);
            if GetConsoleMode(input, &mut mode) == 0 || SetConsoleMode(input, mode & !ECHO) == 0 {
                return Err(io::Error::last_os_error());
            }
            let result = io::stdin().read_line(&mut line);
            SetConsoleMode(input, mode);
            result.map(|_| line)
        }
    }
}

fn list() -> String {
    let option = |option: &tools::Opt| {
        let value = match option.kind {
            "choice" => option.choices.join("|"),
            "password" => return String::new(),
            _ => "1-3,5".into(),
        };
        let text = format!("--{} {value}", option.id);
        if option.required {
            format!(" {text}")
        } else {
            format!(" [{text}]")
        }
    };
    let line = |tool: &Tool| {
        format!(
            "  {}{}\n",
            tool.id,
            tool.options.iter().map(option).collect::<String>()
        )
    };
    TOOLS.iter().map(line).collect()
}

fn help() -> String {
    format!(
        "Ringus: PDF tools. The files stay on this computer.

Usage:
  ringus                                   open the app
  ringus <tool> <files...> [options]       run a tool
  ringus inspect <files...>                show the tools that fit the files
  ringus tools                             show all the tools

Options:
  -o <folder>         the folder for the new files (default: the folder of the first file)
  --json              write the result as JSON
  --password-stdin    read the password from the first line of stdin
  -h, --help          show this text

Tools:
{}",
        list()
    )
}

fn message(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::PasswordRequired => {
            "a password is necessary. Use a terminal or --password-stdin."
        }
        ErrorCode::WrongPassword => "the password is not correct.",
        ErrorCode::DamagedFile => "a file is damaged.",
        ErrorCode::UnsupportedFile => "the tool does not accept these files.",
        ErrorCode::FileTooLarge => "a file is too large.",
        ErrorCode::InvalidOption => "an option is not correct for this file.",
        ErrorCode::CannotWrite => "the app cannot write into the folder.",
        ErrorCode::MissingProgram => "this installation does not include markitdown.",
        ErrorCode::Cancelled => "the job was cancelled.",
        ErrorCode::Internal => "the app failed.",
    }
}
