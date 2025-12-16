use core::result::Result;

/// Erreur générique pour un accès au device.
#[derive(Debug)]
pub enum DeviceError {
    OutOfBounds,
    IoError,
}

/// Abstraction d’un périphérique bloc (ex : une image disque).
pub trait BlockDevice {
    fn sector_size(&self) -> u16;
    fn sector_count(&self) -> u64;
    fn read_sectors(&self, lba: u64, count: usize, buf: &mut [u8])
        -> Result<(), DeviceError>;
}

pub trait BlockDeviceWrite {
    fn write_sector(&self, lba: u64, buf: &[u8]) -> Result<(), DeviceError>;
}