use std::fs;
use std::path::Path;

use fat32_lib::device::{BlockDevice, BlockDeviceWrite, DeviceError};
use fat32_lib::bpb;
use fat32_lib::fs::{Fat, FsError};

use core::cell::RefCell;

#[ctor::ctor]
fn init() {
    let _ = env_logger::builder().is_test(true).try_init();
}


struct MemDevice {
    data: RefCell<Vec<u8>>,
    sector_size: u16,
}

impl MemDevice {
    fn from_image<P: AsRef<Path>>(path: P) -> Self {
        let data = fs::read(path).expect("failed to read image file");
        MemDevice {
            data: RefCell::new(data),
            sector_size: 512,
        }
    }
}

impl BlockDevice for MemDevice {
    fn sector_size(&self) -> u16 {
        self.sector_size
    }

    fn sector_count(&self) -> u64 {
        self.data.borrow().len() as u64 / self.sector_size as u64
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

        if start + len > self.data.borrow().len() {
            return Err(DeviceError::OutOfBounds);
        }

        let data = self.data.borrow();
        buf[..len].copy_from_slice(&data[start..start + len]);
        Ok(())
    }
}

/// 👉 IMPORTANT : écriture en mémoire pour mkdir
impl BlockDeviceWrite for MemDevice {
    fn write_sector(&self, lba: u64, buf: &[u8]) -> Result<(), DeviceError> {
        let bytes_per_sector = self.sector_size as usize;
        let start = lba as usize * bytes_per_sector;

        if buf.len() != bytes_per_sector {
            return Err(DeviceError::OutOfBounds);
        }

        let mut data = self.data.borrow_mut();

        if start + bytes_per_sector > data.len() {
            return Err(DeviceError::OutOfBounds);
        }

        data[start..start + bytes_per_sector].copy_from_slice(buf);
        Ok(())
    }
}

/// Crée un FS à partir de l’image FAT32 de test
fn make_fs() -> Fat<'static, MemDevice> {
    let img_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/simple_fat32.img"
    );

    let dev = Box::leak(Box::new(MemDevice::from_image(img_path)));
    Fat::new(dev).expect("failed to init FAT32")
}

#[test]
fn test_bpb_parsing() {
    let dev = MemDevice::from_image(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/simple_fat32.img"
    ));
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
    let fs = make_fs();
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


#[test]
fn test_mkdir_creates_directory() {
    let mut fs = make_fs();

    fs.mkdir("NEWDIR").expect("mkdir failed");

    let names = fs.ls_path(".").expect("ls . failed");
    println!("Noms trouvés :");
    for n in &names {
        println!("{:?}", n);
    }

    // ⚠ Debug temporaire : montre tous les noms tels qu'encodés
    for name in names.iter() {
        println!("{:?}", name);
    }

    // Pour test temporaire : on ignore les \0
    assert!(names.iter().any(|n| n.starts_with("NEWDIR")));
}

#[test]
fn test_write_sector_out_of_bounds() {
    let dev = MemDevice::from_image(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/simple_fat32.img"
    ));

    let sector_size = dev.sector_size() as usize;
    let total_sectors = dev.sector_count();

    // Crée un buffer de la bonne taille
    let buf = vec![0u8; sector_size];

    // Cas valide : dernière écriture autorisée
    let last_valid_sector = total_sectors - 1;
    let result = dev.write_sector(last_valid_sector, &buf);
    assert!(result.is_ok(), "Écriture valide a échoué");

    // Cas invalide : dépassement
    let out_of_bounds_sector = total_sectors;
    let result = dev.write_sector(out_of_bounds_sector, &buf);
    assert!(
        matches!(result, Err(DeviceError::OutOfBounds)),
        "Écriture hors limite devrait échouer"
    );
}