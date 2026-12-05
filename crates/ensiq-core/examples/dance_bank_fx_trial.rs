//! Prepare the two Dance bank-load trials on a writable copy of a disk.
//!
//! The folder named in the arguments keeps its banks and gains the matching
//! DEMO FX payload. A new sibling folder receives copies of those banks with
//! the per-track fx-control high byte cleared and the pan word left alone.
//!
//! ```text
//! cargo run -p ensiq-core --example dance_bank_fx_trial -- \
//!   /tmp/HD0-BANK-FX-TRIAL.img \
//!   "CDR-16 DANCE/SOUND DEMOS-/SOUNDBANKS-" \
//!   "CDR-16 DANCE/SOUND DEMOS-/DEMO FX-" \
//!   "BANKS NO FX"
//! ```

use ensiq_core::{
    clear_effect_flags_in_folder, embed_effects_in_folder, DirId, EnsoniqName, Volume,
};
use std::env;
use std::fs;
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
        eprintln!("usage: dance_bank_fx_trial IMAGE BANKS_DIR FX_DIR COPY_NAME");
        return ExitCode::from(2);
    };
    let Some(banks_path) = args.next() else {
        eprintln!("missing banks directory");
        return ExitCode::from(2);
    };
    let Some(fx_path) = args.next() else {
        eprintln!("missing effect directory");
        return ExitCode::from(2);
    };
    let Some(copy_name) = args.next() else {
        eprintln!("missing copy folder name");
        return ExitCode::from(2);
    };

    let mut vol = match Volume::open_rw(PathBuf::from(&image).as_path()) {
        Ok(vol) => vol,
        Err(err) => {
            eprintln!("open {image}: {err}");
            return ExitCode::from(1);
        }
    };
    let banks = match dir_at(&vol, &banks_path) {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::from(1);
        }
    };
    let fx = match dir_at(&vol, &fx_path) {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::from(1);
        }
    };
    let parent_path = banks_path.rsplit_once('/').map(|(parent, _)| parent).unwrap_or("");
    let parent = match dir_at(&vol, parent_path) {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::from(1);
        }
    };

    let listing = match vol.read_dir(banks) {
        Ok(listing) => listing,
        Err(err) => {
            eprintln!("list banks: {err}");
            return ExitCode::from(1);
        }
    };
    let tmp = env::temp_dir().join("ensiq-dance-bank-copy");
    if let Err(err) = fs::create_dir_all(&tmp) {
        eprintln!("temp dir: {err}");
        return ExitCode::from(1);
    }
    let mut extracted = Vec::new();
    for entry in &listing.entries {
        let efe = tmp.join(format!("bank-{}.efe", entry.index));
        if let Err(err) = vol.extract_efe(banks, entry.index, &efe) {
            eprintln!("extract {} : {err}", entry.name);
            return ExitCode::from(1);
        }
        extracted.push((entry.name.clone(), efe));
    }

    let copy = match vol.create_dir(parent, &EnsoniqName::new(&copy_name)) {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("create {copy_name}: {err}");
            return ExitCode::from(1);
        }
    };
    for (name, efe) in &extracted {
        if let Err(err) = vol.put_efe(copy, name, efe) {
            eprintln!("copy {name}: {err}");
            return ExitCode::from(1);
        }
    }

    let cleared = match clear_effect_flags_in_folder(&mut vol, copy) {
        Ok(n) => n,
        Err(err) => {
            eprintln!("clear fx-control: {err}");
            return ExitCode::from(1);
        }
    };
    let report = match embed_effects_in_folder(&mut vol, banks, fx) {
        Ok(report) => report,
        Err(err) => {
            eprintln!("embed effects: {err}");
            return ExitCode::from(1);
        }
    };
    println!(
        "copied {} banks into {copy_name}, cleared fx-control on {cleared} tracks",
        extracted.len()
    );
    println!(
        "embedded {} effects into {banks_path} (already had effect: {}, skipped: {})",
        report.embedded, report.already_had_effect, report.skipped
    );
    ExitCode::SUCCESS
}
