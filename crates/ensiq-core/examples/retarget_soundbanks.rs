//! Point the banks in the named folders at this volume's device and 7-character label.
//!
//! Slot numbers stay as stored. Other folders are not rewritten.
//!
//! ```text
//! cargo run -p ensiq-core --example retarget_soundbanks -- IMAGE DIR [DIR...]
//! ```

use ensiq_core::{retarget_banks_under, DirId, EnsoniqName, Volume};
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

fn dir_at(vol: &Volume, path: &str) -> Result<DirId, String> {
    let mut dir = DirId::ROOT;
    for part in path.split('/').filter(|part| !part.is_empty()) {
        dir = vol
            .open_dir(dir, &EnsoniqName::new(part))
            .map_err(|err| format!("open {part} in {path}: {err}"))?;
    }
    Ok(dir)
}

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(image) = args.next() else {
        eprintln!("usage: retarget_soundbanks IMAGE DIR [DIR...]");
        return ExitCode::from(2);
    };
    let dirs: Vec<String> = args.collect();
    if dirs.is_empty() {
        eprintln!("missing bank folder");
        return ExitCode::from(2);
    }

    let mut vol = match Volume::open_rw(PathBuf::from(&image).as_path()) {
        Ok(vol) => vol,
        Err(err) => {
            eprintln!("open {image}: {err}");
            return ExitCode::from(1);
        }
    };
    let identity = match vol.identity() {
        Ok(identity) => identity,
        Err(err) => {
            eprintln!("identity: {err}");
            return ExitCode::from(1);
        }
    };
    let label = String::from_utf8_lossy(&identity.volume_label[..7])
        .trim_end()
        .to_string();
    println!("device {} label {label}", identity.device_id);

    let mut tracks = 0usize;
    for path in &dirs {
        let dir = match dir_at(&vol, path) {
            Ok(dir) => dir,
            Err(err) => {
                eprintln!("{err}");
                return ExitCode::from(1);
            }
        };
        match retarget_banks_under(&mut vol, dir) {
            Ok(n) => {
                println!("{path}: {n} tracks");
                tracks += n;
            }
            Err(err) => {
                eprintln!("{path}: {err}");
                return ExitCode::from(1);
            }
        }
    }
    println!("retargeted {tracks} tracks");
    ExitCode::SUCCESS
}
