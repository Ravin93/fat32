use std::env;
use std::path::PathBuf;
use std::str;

use fat32_lib::device::{BlockDevice, DeviceError};
use fat32_lib::fs::{Fat};
use fat32_lib::device::BlockDeviceWrite;

/// BlockDevice simple basé sur un fichier image FAT32.
/// (uniquement pour la CLI)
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

impl BlockDeviceWrite for FileDevice {
    fn write_sector(&self, lba: u64, buf: &[u8]) -> Result<(), DeviceError> {
        use std::io::{Seek, SeekFrom, Write};
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.path)
            .map_err(|_| DeviceError::OutOfBounds)?;

        let offset = lba
            .checked_mul(self.sector_size as u64)
            .ok_or(DeviceError::OutOfBounds)?;

        file.seek(SeekFrom::Start(offset))
            .map_err(|_| DeviceError::OutOfBounds)?;

        file.write_all(buf)
            .map_err(|_| DeviceError::OutOfBounds)?;

        Ok(())
    }
}

impl BlockDevice for FileDevice {
    fn sector_size(&self) -> u16 {
        self.sector_size
    }

    fn sector_count(&self) -> u64 {
        self.sector_count
    }

    fn read_sectors(
        &self,
        lba: u64,
        count: usize,
        buf: &mut [u8],
    ) -> Result<(), DeviceError> {
        let bytes_per_sector = self.sector_size as usize;
        let byte_offset = lba
            .checked_mul(self.sector_size as u64)
            .ok_or(DeviceError::OutOfBounds)? as usize;
        let total_bytes = count * bytes_per_sector;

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
    let mut args = env::args().skip(1);

    let cmd = args
        .next()
        .ok_or_else(|| "missing command (ls | cat | mkdir)".to_string())?;

    let img_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../fat32-lib/tests/data/simple_fat32.img");

        let mut dev =
        FileDevice::open(img_path, 512).map_err(|e| format!("open image failed: {e}"))?;

        let mut fs = Fat::new(&mut dev).map_err(|e| format!("FAT init failed: {:?}", e))?;

    match cmd.as_str() {
        // ------------------------
        // ls
        // ------------------------
        "ls" => {
            let path = args.next().unwrap_or_else(|| "/".to_string());
            let entries = fs
                .ls_path(&path)
                .map_err(|e| format!("ls failed: {:?}", e))?;

            for e in entries {
                println!("{e}");
            }
        }

        // ------------------------
        // cat
        // ------------------------
        "cat" => {
            let path = args
                .next()
                .ok_or_else(|| "missing file path".to_string())?;

            let data = fs
                .read_file(&path)
                .map_err(|e| format!("read_file failed: {:?}", e))?;

            match str::from_utf8(&data) {
                Ok(s) => print!("{s}"),
                Err(_) => {
                    for b in &data {
                        print!("{:02x} ", b);
                    }
                    println!();
                }
            }
        }

        // ------------------------
        // mkdir
        // ------------------------
        "mkdir" => {
            let name = args
                .next()
                .ok_or_else(|| "missing directory name".to_string())?;

            fs.mkdir(&name)
                .map_err(|e| format!("mkdir failed: {:?}", e))?;
        }

        _ => {
            return Err("unknown command (ls | cat | mkdir)".to_string());
        }
    }

    Ok(())
}