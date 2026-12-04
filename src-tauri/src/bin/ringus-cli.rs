//! The command line on Windows. There, a terminal does not wait for an app with windows and does not get
//! its exit code. This small console program runs `ringus` and waits for it.

use std::{
    env,
    process::{Command, ExitCode},
};

fn main() -> ExitCode {
    let Ok(exe) = env::current_exe() else {
        return ExitCode::FAILURE;
    };
    let app = exe.with_file_name(format!("ringus{}", env::consts::EXE_SUFFIX));
    // Without arguments, this program shows the help. It does not open the app.
    let help = (env::args_os().len() < 2).then_some("--help");
    match Command::new(app)
        .args(env::args_os().skip(1))
        .args(help)
        .status()
    {
        Ok(status) => ExitCode::from(
            status
                .code()
                .and_then(|code| u8::try_from(code).ok())
                .unwrap_or(1),
        ),
        Err(_) => ExitCode::FAILURE,
    }
}
