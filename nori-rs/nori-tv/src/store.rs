//! The saved sign-in, shared by every Nori process of this person.

use std::fs::File;
use std::fs::TryLockError;
use std::io;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use chrono::DateTime;
use chrono::Utc;
use serde::Deserialize;
use serde::Serialize;

const LINK_FILENAME: &str = "nori-tv-link.json";
const LOCK_FILENAME: &str = "nori-tv-link.lock";
/// Longer than one renewal may take.
const LOCK_DEADLINE: Duration = Duration::from_secs(45);

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct SignIn {
    pub(crate) connector_id: String,
    pub(crate) access_token: String,
    pub(crate) refresh_token: String,
    pub(crate) access_expires_at: DateTime<Utc>,
}

#[derive(Debug)]
pub(crate) struct Store {
    nori_home: PathBuf,
}

impl Store {
    pub(crate) fn new(nori_home: &Path) -> Self {
        Self {
            nori_home: nori_home.to_path_buf(),
        }
    }

    pub(crate) fn read(&self) -> io::Result<Option<SignIn>> {
        let raw = match std::fs::read(self.nori_home.join(LINK_FILENAME)) {
            Ok(raw) => raw,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        // The parser's own message could quote the sign-in.
        serde_json::from_slice(&raw).map(Some).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{LINK_FILENAME} is damaged; delete it and link the TV again"),
            )
        })
    }

    pub(crate) fn write(&self, sign_in: &SignIn) -> io::Result<()> {
        // Temporary files are readable only by their owner.
        let mut file = tempfile::NamedTempFile::new_in(&self.nori_home)?;
        file.write_all(&serde_json::to_vec(sign_in)?)?;
        file.as_file().sync_all()?;
        file.persist(self.nori_home.join(LINK_FILENAME))?;
        Ok(())
    }

    pub(crate) fn remove(&self) -> io::Result<()> {
        std::fs::remove_file(self.nori_home.join(LINK_FILENAME))
    }

    /// Held until the returned file is dropped.
    pub(crate) async fn lock(&self) -> io::Result<File> {
        std::fs::create_dir_all(&self.nori_home)?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.nori_home.join(LOCK_FILENAME))?;
        let acquire = async {
            loop {
                match file.try_lock() {
                    Ok(()) => return Ok(()),
                    Err(TryLockError::WouldBlock) => {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    Err(TryLockError::Error(error)) => return Err(error),
                }
            }
        };
        tokio::time::timeout(LOCK_DEADLINE, acquire)
            .await
            .map_err(|_| {
                io::Error::new(io::ErrorKind::TimedOut, "another Nori process is using it")
            })??;
        Ok(file)
    }
}
