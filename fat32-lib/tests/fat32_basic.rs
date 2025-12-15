use std::fs;
use std::path::Path;

use fat32_lib::device::{BlockDevice, DeviceError};
use fat32_lib::bpb;
use fat32_lib::fs::{Fat, FsError};

#[ctor::ctor]
fn init() {
    let _ = env_logger::builder().is_test(true).try_init();
}

/// Device en mémoire pour les tests
struct MemDevice {
    data: Vec<u8>,
    sector_size: u16,
}

impl MemDevice {
    fn from_image<P: AsRef<Path>>(path: P) -> Self {
        let data = fs::read(path).expect("failed to read image file");
        MemDevice {
            data,
            sector_size: 512,
        }
    }
}

impl BlockDevice for MemDevice {
    fn sector_size(&self) -> u16 {
        self.sector_size
    }

    fn sector_count(&self) -> u64 {
        self.data.len() as u64 / self.sector_size as u64
    }

    fn read_sectors(
        &self,
        lba: u64,
        count: usize,
        buf: &mut [u8],
    ) -> Result<(), DeviceError> {
        let bytes_per_sector = self.sector_size as usize;
        let start = lba as usize * bytes_per_sector;
        let len = count * bytes_per_sector;

        if start + len > self.data.len() {
            return Err(DeviceError::OutOfBounds);
        }

        buf[..len].copy_from_slice(&self.data[start..start + len]);
        Ok(())
    }
}

/// Crée un FS à partir de l’image FAT32 de test
fn make_fs() -> Fat<'static, MemDevice> {
    let img_path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/simple_fat32.img");
    let dev = Box::leak(Box::new(MemDevice::from_image(img_path)));
    Fat::new(dev).expect("failed to init FAT32")
}

#[test]
fn test_bpb_parsing() {
    let dev = MemDevice::from_image(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/simple_fat32.img"));
    let bpb = bpb::read_from_device(&dev).expect("failed to read BPB");

    assert_eq!(bpb.bytes_per_sector, 512);
    assert!(bpb.sectors_per_cluster > 0);
    assert!(bpb.num_fats > 0);
    assert!(bpb.sector_per_fat > 0);
    assert!(bpb.root_cluster >= 2);
}

#[test]
fn test_ls_root() {
    let fs = make_fs();
    let names = fs.ls_path("/").expect("ls / failed");
    assert!(!names.is_empty());
}

#[test]
fn test_cd_and_ls_subdir() {
    let mut fs = make_fs();
    fs.cd_path("DIR1").expect("cd DIR1 failed");
    let names = fs.ls_path(".").expect("ls . failed");
    assert!(!names.is_empty());
}

#[test]
fn test_read_file_simple() {
    let _ = env_logger::builder().is_test(true).try_init();
    let fs = make_fs();

    // au lieu de "README.TXT"
    let data = fs.read_file("README.TXT").expect("read_file failed");
    
    let content = String::from_utf8_lossy(&data);
    assert!(content.contains("Hello from FAT32 root"));
}

#[test]
fn test_read_file_not_found() {
    let fs = make_fs();
    let err = fs.read_file("NOPE.TXT").unwrap_err();
    assert!(matches!(err, FsError::NotFound));
}

#[test]
fn test_read_file_on_directory() {
    let fs = make_fs();
    let err = fs.read_file("DIR1").unwrap_err();
    assert!(matches!(err, FsError::NotAFile));
}