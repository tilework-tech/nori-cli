//! The last known answer on whether to offer Nori TV to this person.

use std::io;
use std::io::Write;
use std::path::Path;

use serde::Deserialize;
use serde::Serialize;

const OFFER_FILENAME: &str = "nori-tv.json";

#[derive(Debug, Serialize, Deserialize)]
struct Offer {
    offered: bool,
}

/// False until an answer was saved.
pub fn read_offer(nori_home: &Path) -> bool {
    std::fs::read(nori_home.join(OFFER_FILENAME))
        .ok()
        .and_then(|raw| serde_json::from_slice::<Offer>(&raw).ok())
        .is_some_and(|offer| offer.offered)
}

pub fn write_offer(nori_home: &Path, offered: bool) -> io::Result<()> {
    std::fs::create_dir_all(nori_home)?;
    let mut file = tempfile::NamedTempFile::new_in(nori_home)?;
    file.write_all(&serde_json::to_vec(&Offer { offered })?)?;
    file.persist(nori_home.join(OFFER_FILENAME))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_the_last_answer() {
        let home = tempfile::tempdir().expect("tempdir");
        assert!(!read_offer(home.path()));
        write_offer(home.path(), true).expect("write");
        assert!(read_offer(home.path()));
        write_offer(home.path(), false).expect("write");
        assert!(!read_offer(home.path()));
    }
}
