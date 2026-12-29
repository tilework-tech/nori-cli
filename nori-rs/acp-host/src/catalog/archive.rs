//! Reading an agent archive safely.

use std::fs::File;
use std::io::Read;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Context;
use anyhow::Result;
use url::Url;

/// More than any agent needs; stops an archive that expands without end.
const MAX_UNPACKED_BYTES: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    TarGz,
    TarBz2,
    Zip,
    /// The download is the program itself.
    Bare,
}

/// `cmd` of a registry entry as a path inside the unpacked archive. Some
/// entries write Windows separators.
pub(super) fn program_path(cmd: &str) -> Result<PathBuf> {
    let cmd = cmd.replace('\\', "/");
    let path: PathBuf = Path::new(&cmd)
        .components()
        .filter(|component| *component != Component::CurDir)
        .collect();
    anyhow::ensure!(
        path.file_name().is_some()
            && !cmd.contains([':', '\0'])
            && path
                .components()
                .all(|component| matches!(component, Component::Normal(_))),
        "the program {cmd:?} is not a path inside the archive"
    );
    Ok(path)
}

/// An archive address: HTTPS, or plain HTTP to this machine.
pub(super) fn checked_url(url: &str) -> Result<Url> {
    let url = Url::parse(url).with_context(|| format!("invalid archive address {url:?}"))?;
    anyhow::ensure!(
        url.scheme() == "https" || (url.scheme() == "http" && is_this_machine(&url)),
        "the archive address {url} is not HTTPS"
    );
    Ok(url)
}

pub(crate) fn is_this_machine(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(name)) => name == "localhost",
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

fn format_of(url: &Url) -> Result<Format> {
    let name = url.path().to_ascii_lowercase();
    let ends = |suffixes: &[&str]| suffixes.iter().any(|suffix| name.ends_with(suffix));
    if ends(&[".tar.gz", ".tgz"]) {
        Ok(Format::TarGz)
    } else if ends(&[".tar.bz2", ".tbz2"]) {
        Ok(Format::TarBz2)
    } else if ends(&[".zip"]) {
        Ok(Format::Zip)
    } else if ends(&[
        ".dmg",
        ".pkg",
        ".deb",
        ".rpm",
        ".msi",
        ".appimage",
        ".tar.xz",
        ".tar.zst",
        ".7z",
    ]) {
        anyhow::bail!("{url} is not an archive format the ACP registry supports")
    } else {
        Ok(Format::Bare)
    }
}

/// Unpack the file at `download`, which came from `url`, into `folder` and
/// make sure it holds the program `cmd`.
pub(super) fn unpack(download: &Path, url: &Url, folder: &Path, cmd: &Path) -> Result<()> {
    let program = folder.join(cmd);
    let file = File::open(download).context("open the download")?;
    match format_of(url)? {
        Format::TarGz => unpack_tar(flate2::read::MultiGzDecoder::new(file), folder)?,
        Format::TarBz2 => unpack_tar(bzip2::read::MultiBzDecoder::new(file), folder)?,
        Format::Zip => {
            let mut archive = zip::ZipArchive::new(file).context("read the zip archive")?;
            let mut unpacked = 0;
            for index in 0..archive.len() {
                unpacked += archive.by_index_raw(index)?.size();
            }
            anyhow::ensure!(
                unpacked <= MAX_UNPACKED_BYTES,
                "the archive unpacks to more than {MAX_UNPACKED_BYTES} bytes"
            );
            archive.extract(folder).context("unpack the zip archive")?;
        }
        Format::Bare => {
            if let Some(parent) = program.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(download, &program).context("copy the program")?;
        }
    }
    // A link in the archive must not make Nori run a file outside it.
    let inside = program
        .canonicalize()
        .ok()
        .filter(|path| path.is_file())
        .zip(folder.canonicalize().ok())
        .is_some_and(|(path, folder)| path.starts_with(folder));
    anyhow::ensure!(
        inside,
        "the archive does not contain the program {}",
        cmd.display()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(&program)?.permissions();
        permissions.set_mode(permissions.mode() | 0o755);
        std::fs::set_permissions(&program, permissions)?;
    }
    Ok(())
}

/// `tar` refuses entries that would land outside `folder`, also through links
/// the archive itself created.
fn unpack_tar(reader: impl Read, folder: &Path) -> Result<()> {
    tar::Archive::new(reader.take(MAX_UNPACKED_BYTES))
        .unpack(folder)
        .context("unpack the tar archive")
}
