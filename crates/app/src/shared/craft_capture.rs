//! Cooperating GPUI processes share this gate. It does not mediate OS tools.
//! A capture does not hold a reader lock while collecting pixels: opening a
//! protected surface invalidates that result even if the surface closes again.
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};

fn path() -> io::Result<PathBuf> {
    let dir = dirs::data_dir()
        .ok_or_else(|| io::Error::other("no user data directory"))?
        .join("gentle-shell-gpui");
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join("craft-capture-generation"))
}

fn open(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

fn generation(file: &mut File) -> io::Result<u64> {
    if file.metadata()?.len() == 0 {
        return Ok(0);
    }
    file.rewind()?;
    let mut bytes = [0; 8];
    file.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

pub fn protect() -> io::Result<File> {
    protect_at(&path()?)
}

fn protect_at(path: &Path) -> io::Result<File> {
    let mut file = open(path)?;
    file.try_lock()?;
    let next = generation(&mut file)?
        .checked_add(1)
        .ok_or_else(|| io::Error::other("generation exhausted"))?;
    file.rewind()?;
    file.write_all(&next.to_le_bytes())?;
    file.sync_data()?;
    Ok(file)
}

pub fn permit() -> io::Result<(File, u64)> {
    permit_at(&path()?)
}

fn permit_at(path: &Path) -> io::Result<(File, u64)> {
    let mut file = open(path)?;
    file.try_lock_shared()?;
    let epoch = generation(&mut file)?;
    Ok((file, epoch))
}

/// Hold this guard through writing the file and returning its path.
pub fn publication(epoch: u64) -> io::Result<File> {
    publication_at(&path()?, epoch)
}

fn publication_at(path: &Path, epoch: u64) -> io::Result<File> {
    let (file, current) = permit_at(path)?;
    if current != epoch {
        return Err(io::Error::other("screen capture revoked"));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_capture_is_invalid_after_release() {
        let path = std::env::temp_dir().join(format!("craft-gate-{}", std::process::id()));
        let (read, before) = permit_at(&path).unwrap();
        drop(read);
        let guard = protect_at(&path).unwrap();
        assert!(permit_at(&path).is_err());
        drop(guard);
        let output = path.with_extension("png");
        let late = publication_at(&path, before)
            .and_then(|_guard| std::fs::write(&output, b"synthetic pixels"));
        assert!(late.is_err());
        assert!(!output.exists());
        let (publication, _) = permit_at(&path).unwrap();
        assert!(protect_at(&path).is_err());
        drop(publication);
        std::fs::remove_file(path).unwrap();
    }
}
