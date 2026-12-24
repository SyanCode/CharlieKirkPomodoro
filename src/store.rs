//! Lecture / écriture de petits fichiers JSON (réglages, statistiques).

use serde::{de::DeserializeOwned, Serialize};
use std::io;
use std::path::Path;

/// `None` si le fichier n'existe pas. Un fichier illisible est mis de côté (`.bak`), pas écrasé.
pub fn load<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    match serde_json::from_str(&text) {
        Ok(v) => Some(v),
        Err(_) => {
            let _ = std::fs::rename(path, path.with_extension("json.bak"));
            None
        }
    }
}

/// Écrit dans un fichier temporaire puis renomme : une coupure ne laisse jamais un fichier à moitié écrit.
pub fn save<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_corrupt_file_is_kept_aside() {
        let dir = std::env::temp_dir().join(format!("ckp-store-{}", std::process::id()));
        let path = dir.join("x.json");
        assert_eq!(load::<Vec<u32>>(&path), None);
        save(&path, &vec![1, 2]).unwrap();
        save(&path, &vec![1, 2, 3]).unwrap();
        assert_eq!(load(&path), Some(vec![1, 2, 3]));
        std::fs::write(&path, "{oups").unwrap();
        assert_eq!(load::<Vec<u32>>(&path), None);
        assert!(dir.join("x.json.bak").exists());
        std::fs::remove_dir_all(dir).ok();
    }
}
