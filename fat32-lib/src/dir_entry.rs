use alloc::string::String;
use alloc::format;
use alloc::string::ToString;
use crate::fs::FsError;

#[derive(Debug)]
pub struct DirEntry {
    pub name: String,
    pub is_dir: bool,
    pub start_cluster: u32,
    pub size: u32,
}
/// Parse une entrée de répertoire FAT32 (32 octets).
/// Ignore les entrées LFN ou supprimées.
/// Retourne `Some(DirEntry)` si valide, sinon `None`.
pub fn parse_dir_entry(entry: &[u8]) -> Option<DirEntry> {
    if entry.len() != 32 {
        return None;
    }

    // Entrée vide (fin de répertoire)
    if entry[0] == 0x00 {
        return None;
    }

    // Entrée supprimée
    if entry[0] == 0xE5 {
        return None;
    }

    // LFN (Long File Name)
    if entry[11] == 0x0F {
        return None;
    }

    // Nom 8.3 (0..=10)
    let raw_name = &entry[0..11];
    let name = parse_short_name(raw_name);

    let is_dir = (entry[11] & 0x10) != 0;

    let cluster_low = u16::from_le_bytes([entry[26], entry[27]]) as u32;
    let cluster_high = u16::from_le_bytes([entry[20], entry[21]]) as u32;
    let start_cluster = (cluster_high << 16) | cluster_low;

    let size = u32::from_le_bytes([entry[28], entry[29], entry[30], entry[31]]);

    Some(DirEntry {
        name,
        is_dir,
        start_cluster,
        size,
    })
}

/// Convertit un nom FAT32 8.3 en `String` affichable.
fn parse_short_name(raw: &[u8]) -> String {
    let name = &raw[0..8];
    let ext = &raw[8..11];

    let name_str = String::from_utf8_lossy(name).trim_end().to_string();
    let ext_str = String::from_utf8_lossy(ext).trim_end().to_string();

    if ext_str.is_empty() {
        name_str
    } else {
        format!("{}.{}", name_str, ext_str)
    }
}

pub fn make_short_name(name: &str) -> Result<[u8; 11], FsError> {
    let mut out = [b' '; 11];

    let name = name.trim();

    if name.is_empty() {
        return Err(FsError::NotFound);
    }

    let mut parts = name.splitn(2, '.');
    let base = parts.next().unwrap();
    let ext  = parts.next();

    if base.len() > 8 {
        return Err(FsError::NotFound);
    }

    for (i, b) in base.bytes().enumerate() {
        out[i] = b.to_ascii_uppercase();
    }

    if let Some(ext) = ext {
        if ext.len() > 3 {
            return Err(FsError::NotFound);
        }

        for (i, b) in ext.bytes().enumerate() {
            out[8 + i] = b.to_ascii_uppercase();
        }
    }

    Ok(out)
}