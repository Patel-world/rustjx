use std::process::Command;

use crate::{Result, error, find_on_path, run};

pub(super) fn install() -> Result<()> {
    if !cfg!(any(target_os = "macos", target_os = "linux")) {
        return Err(error(
            "cargo rustjx cloud install supports macOS and Linux only. Install rjx-cloud with cargo install rjx-cloud --locked.",
        ));
    }
    if let Some(rjx) = find_on_path("rjx") {
        return Err(error(format!(
            "Found existing rjx at {}. Not installing to avoid overwriting it.",
            rjx.display()
        )));
    }
    run(Command::new("cargo").args(["install", "rjx-cloud", "--locked"]))?;
    println!(
        "Installed rjx. Check the version with `rjx --version`. If `rjx` is not found, add Cargo's bin directory, usually ~/.cargo/bin, to PATH."
    );
    Ok(())
}
