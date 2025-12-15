use std::env;
use std::path::PathBuf;
use std::str;

use fat32_lib::device::{BlockDevice, DeviceError};
use fat32_lib::fs::{Fat, FsError};

/// Simple BlockDevice implementation that reads from a FAT32 image on disk.
///
/// This is only for the CLI (uses std); the library itself reste en no_std.
struct FileDevice {
    path: PathBuf,
    sector_size: u16,
    sector_count: u64,
}

impl FileDevice {
    fn open(path: PathBuf, sector_size: u16) -> Result<Self, std::io::Error> {
        let metadata = std::fs::metadata(&path)?;
        let len = metadata.len();
        let sector_count = len / sector_size as u64;
        Ok(Self {
            path,
            sector_size,
            sector_count,
        })
    }
}

impl BlockDevice for FileDevice {
    fn sector_size(&self) -> u16 {
        self.sector_size
    }

    fn sector_count(&self) -> u64 {
        self.sector_count
    }

    fn read_sectors(&self, lba: u64, count: usize, buf: &mut [u8]) -> Result<(), DeviceError> {
        let bytes_per_sector = self.sector_size as usize;
        let byte_offset = lba
            .checked_mul(self.sector_size as u64)
            .ok_or(DeviceError::OutOfBounds)? as usize;
        let total_bytes = count * bytes_per_sector;

        // Lire l'image en entier à chaque appel (suffisant pour la démo / le devoir).
        let file_bytes =
            std::fs::read(&self.path).map_err(|_| DeviceError::OutOfBounds)?;

        if byte_offset + total_bytes > file_bytes.len() {
            return Err(DeviceError::OutOfBounds);
        }

        buf[..total_bytes]
            .copy_from_slice(&file_bytes[byte_offset..byte_offset + total_bytes]);
        Ok(())
    }
}

fn main() {
    if let Err(e) = real_main() {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}

fn real_main() -> Result<(), String> {
    let mut args = env::args().skip(1); // on saute le nom du binaire

    let cmd = args
        .next()
        .ok_or_else(|| "missing command: expected `ls` or `cat`".to_string())?;

    let path_arg = args.next().unwrap_or_else(|| "/".to_string());

    // On pointe vers l'image utilisée dans les tests :
    // fat32-lib/tests/data/simple_fat32.img
    let img_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../fat32-lib/tests/data/simple_fat32.img");

    let dev =
        FileDevice::open(img_path, 512).map_err(|e| format!("failed to open image: {e}"))?;

    let mut fs =
        Fat::new(&dev).map_err(|e: FsError| format!("failed to init FAT filesystem: {:?}", e))?;

    match cmd.as_str() {
        "ls" => {
            // Gestion de quelques cas courants :
            //  - "/" ou "." : racine
            //  - "/DIR1" : on se déplace dans DIR1 puis on liste "."
            //  - "DIR1" : chemin relatif depuis le répertoire courant
            let entries = if path_arg == "/" || path_arg == "." {
                fs.ls_path("/")
                    .map_err(|e| format!("ls failed: {:?}", e))?
            } else if path_arg.starts_with('/') {
                let sub = &path_arg[1..]; // on enlève le slash initial
                fs.cd_path(sub)
                    .map_err(|e| format!("cd failed: {:?}", e))?;
                fs.ls_path(".")
                    .map_err(|e| format!("ls failed: {:?}", e))?
            } else {
                fs.ls_path(&path_arg)
                    .map_err(|e| format!("ls failed: {:?}", e))?
            };

            for name in entries {
                println!("{name}");
            }
        }
        "cat" => {
            // Pour read_file, on enlève le slash initial si présent,
            // puis on sépare éventuellement chemin de dossier et nom de fichier.
            let mut p = path_arg.as_str();
            if p.starts_with('/') {
                p = &p[1..];
            }

            let (dir_part, file_part) = match p.rsplit_once('/') {
                Some((dir, file)) => (Some(dir), file),
                None => (None, p),
            };

            if let Some(dir) = dir_part {
                fs.cd_path(dir)
                    .map_err(|e| format!("cd failed: {:?}", e))?;
            }

            let data = fs
                .read_file(file_part)
                .map_err(|e| format!("read_file failed: {:?}", e))?;

            match str::from_utf8(&data) {
                Ok(s) => print!("{s}"),
                Err(_) => {
                    // Si ce n'est pas du texte UTF-8, on affiche en hexa
                    for byte in &data {
                        print!("{:02x} ", byte);
                    }
                    println!();
                }
            }
        }
        other => {
            return Err(format!(
                "unknown command `{other}`. Use: `ls <path>` or `cat <path>`"
            ));
        }
    }

    Ok(())
}