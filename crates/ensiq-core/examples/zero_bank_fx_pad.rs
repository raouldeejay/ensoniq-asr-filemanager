//! Copy a bank folder onto a disk and zero effect-pad bytes that are not `0000 ffff`.
//!
//! Pan, fx-control, and every conforming pad byte stay as they were.
//!
//! ```text
//! cargo run -p ensiq-core --example zero_bank_fx_pad -- \
//!   HD0-TEST.img /tmp/HD0-BANK-FX-TRIAL.img \
//!   "CDR-16 DANCE/SOUND DEMOS-/SOUNDBANKS-" "PAD ZEROED"
//! ```

use ensiq_core::{zero_effect_pad_in_folder, DirId, EnsoniqName, Volume};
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
    let Some(src_image) = args.next() else {
        eprintln!("usage: zero_bank_fx_pad SRC_IMAGE DST_IMAGE BANKS_DIR COPY_NAME");
        return ExitCode::from(2);
    };
    let Some(dst_image) = args.next() else {
        eprintln!("missing destination image");
        return ExitCode::from(2);
    };
    let Some(banks_path) = args.next() else {
        eprintln!("missing banks directory");
        return ExitCode::from(2);
    };
    let Some(copy_name) = args.next() else {
        eprintln!("missing copy folder name");
        return ExitCode::from(2);
    };

    let src = match Volume::open(PathBuf::from(&src_image).as_path()) {
        Ok(vol) => vol,
        Err(err) => {
            eprintln!("open {src_image}: {err}");
            return ExitCode::from(1);
        }
    };
    let mut dst = match Volume::open_rw(PathBuf::from(&dst_image).as_path()) {
        Ok(vol) => vol,
        Err(err) => {
            eprintln!("open {dst_image}: {err}");
            return ExitCode::from(1);
        }
    };
    let src_banks = match dir_at(&src, &banks_path) {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("source: {err}");
            return ExitCode::from(1);
        }
    };
    let parent_path = banks_path.rsplit_once('/').map(|(parent, _)| parent).unwrap_or("");
    let parent = match dir_at(&dst, parent_path) {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("dest: {err}");
            return ExitCode::from(1);
        }
    };
    let listing = match src.read_dir(src_banks) {
        Ok(listing) => listing,
        Err(err) => {
            eprintln!("list: {err}");
            return ExitCode::from(1);
        }
    };
    let tmp = env::temp_dir().join("ensiq-pad-zero-copy");
    if let Err(err) = fs::create_dir_all(&tmp) {
        eprintln!("temp dir: {err}");
        return ExitCode::from(1);
    }
    let mut extracted = Vec::new();
    for entry in &listing.entries {
        let efe = tmp.join(format!("pad-{}.efe", entry.index));
        if let Err(err) = src.extract_efe(src_banks, entry.index, &efe) {
            eprintln!("extract {}: {err}", entry.name);
            return ExitCode::from(1);
        }
        extracted.push((entry.name.clone(), efe));
    }
    let copy = match dst.create_dir(parent, &EnsoniqName::new(&copy_name)) {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("create {copy_name}: {err}");
            return ExitCode::from(1);
        }
    };
    for (name, efe) in &extracted {
        if let Err(err) = dst.put_efe(copy, name, efe) {
            eprintln!("copy {name}: {err}");
            return ExitCode::from(1);
        }
    }
    let files = match zero_effect_pad_in_folder(&mut dst, copy) {
        Ok(n) => n,
        Err(err) => {
            eprintln!("zero pad: {err}");
            return ExitCode::from(1);
        }
    };
    println!("copied {} banks into {copy_name}, zeroed the odd pad bytes in {files}", extracted.len());
    ExitCode::SUCCESS
}
