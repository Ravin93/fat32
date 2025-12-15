use crate::device::{BlockDevice, DeviceError};

pub struct Bpb {
    pub bytes_per_sector: u16,
    pub sectors_per_cluster: u8,
    pub reserved_sector_count: u16,
    pub num_fats: u8,
    pub sector_per_fat: u32,
    pub root_cluster: u32,
}

pub fn read_from_device(device: &impl BlockDevice) -> Result<Bpb, DeviceError> {
    let mut sector = [0u8; 512];
    device.read_sectors(0, 1, &mut sector)?;

    let bytes_per_sector = u16::from_le_bytes([sector[11], sector[12]]);
    let sectors_per_cluster = sector[13];
    let reserved_sector_count = u16::from_le_bytes([sector[14], sector[15]]);
    let num_fats = sector[16];
    let sector_per_fat = u32::from_le_bytes([
        sector[36],
        sector[37],
        sector[38],
        sector[39],
    ]);
    let root_cluster = u32::from_le_bytes([
        sector[44],
        sector[45],
        sector[46],
        sector[47],
    ]);

    Ok(Bpb {
        bytes_per_sector,
        sectors_per_cluster,
        reserved_sector_count,
        num_fats,
        sector_per_fat,
        root_cluster,
    })
}
