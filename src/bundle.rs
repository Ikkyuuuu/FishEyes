use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Cursor},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use windows_sys::Win32::System::LibraryLoader::{
    FindResourceW, GetModuleHandleW, LoadResource, LockResource, SizeofResource,
};

pub fn data_dir() -> Result<PathBuf> {
    #[cfg(test)]
    return Ok(std::env::current_dir()?.join("artifacts/test-results/rust"));
    #[cfg(not(test))]
    Ok(
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is missing")?)
            .join("FishEyes"),
    )
}
fn resource(id: usize) -> Result<&'static [u8]> {
    // The resources live in the current executable's read-only mapping for
    // the lifetime of this process. Neither handle needs to be released.
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let entry = FindResourceW(module, id as _, 10 as _);
        ensure!(!entry.is_null(), "Missing Windows resource {id}");
        let size = SizeofResource(module, entry);
        let loaded = LoadResource(module, entry);
        ensure!(
            !loaded.is_null() && size > 0,
            "Failed to load resource {id}"
        );
        let ptr = LockResource(loaded);
        ensure!(!ptr.is_null(), "Invalid resource {id}");
        Ok(std::slice::from_raw_parts(ptr.cast(), size as usize))
    }
}

fn hash_file(path: &Path) -> Result<String> {
    let mut sha = Sha256::new();
    io::copy(&mut File::open(path)?, &mut sha)?;
    Ok(format!("{:x}", sha.finalize()))
}

fn install(path: &Path, mut input: impl io::Read) -> Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let tmp = path.with_added_extension(format!("{}.tmp", std::process::id()));
    let mut file = File::create(&tmp)?;
    io::copy(&mut input, &mut file)?;
    drop(file);
    fs::rename(tmp, path)?;
    Ok(())
}
pub fn runtime() -> Result<PathBuf> {
    const HASH: &str = "7e39e2bdbba836d98071ef28620735ba36a47c554cf794585269aecc50fab0da";
    let dll = data_dir()?.join("runtime/1.30.0/onnxruntime.dll");
    if hash_file(&dll).ok().as_deref() != Some(HASH) {
        let data = resource(102)?;
        ensure!(
            format!("{:x}", Sha256::digest(data)) == HASH,
            "ONNX checksum mismatch"
        );
        if let Err(e) = install(&dll, data)
            && hash_file(&dll).ok().as_deref() != Some(HASH)
        {
            return Err(e);
        }
    }
    Ok(dll)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    version: String,
    url: String,
    sha256: String,
    executable: String,
    executable_sha256: String,
}
fn manifest() -> Manifest {
    serde_json::from_str(include_str!("../assets/engine/stockfish.json"))
        .expect("Invalid Stockfish manifest")
}
pub fn archive_hash() -> Result<String> {
    let hash = format!("{:x}", Sha256::digest(resource(101)?));
    ensure!(
        hash == manifest().sha256,
        "Stockfish archive checksum mismatch"
    );
    Ok(hash)
}

pub fn stockfish(check: &impl Fn() -> Result<()>) -> Result<PathBuf> {
    let m = manifest();
    let dir =
        data_dir()?
            .join("engines")
            .join(format!("stockfish-{}-{}", m.version, &m.sha256[..12]));
    fs::create_dir_all(&dir)?;
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("install.lock"))?;
    loop {
        check()?;
        match lock.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(50)),
            Err(fs::TryLockError::Error(e)) => return Err(e.into()),
        }
    }
    let exe = dir.join(&m.executable);
    let marker = dir.join("installed.txt");
    if marker.is_file() && exe.is_file() && hash_file(&exe)? == m.executable_sha256 {
        return Ok(exe);
    }
    archive_hash()?;
    let mut zip = zip::ZipArchive::new(Cursor::new(resource(101)?))?;
    for i in 0..zip.len() {
        check()?;
        let mut entry = zip.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let path = entry
            .enclosed_name()
            .context("Invalid Stockfish archive path")?;
        install(&dir.join(path), &mut entry)?;
    }
    ensure!(
        hash_file(&exe)? == m.executable_sha256,
        "Stockfish executable checksum mismatch"
    );
    fs::write(
        dir.join("source.txt"),
        format!(
            "Stockfish {}, GPL-3.0. Exact distribution {}\nSource, license and build instructions are included in stockfish/.\n",
            m.version, m.url
        ),
    )?;
    fs::write(marker, m.sha256)?;
    Ok(exe)
}
