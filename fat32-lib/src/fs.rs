use alloc::vec::Vec;
use crate::bpb::read_from_device;
use alloc::vec;
use alloc::string::{String, ToString};
use log::info;
use crate::bpb::Bpb;
use crate::device::{BlockDevice, DeviceError};
use crate::path::{parse_path, normalize_path, file_name};


#[derive(Debug)]
pub enum FsError {
    Device(DeviceError),
    NotFat,
    NotFound,
    NotAFile,
    NotADirectory,
}

pub struct Fat<'a, D: BlockDevice> {
    dev: &'a D,
    pub bpb: Bpb,
    current_dir_cluster: u32,
}

impl<'a, D: BlockDevice> Fat<'a, D> {
    pub fn new(dev: &'a D) -> Result<Self, FsError> {
        let bpb = read_from_device(dev).map_err(FsError::Device)?;
        let root = bpb.root_cluster;
        Ok(Fat {
            dev,
            bpb,
            current_dir_cluster: root,
        })
}


    fn find_file_entry(&self, path: &str) -> Result<(u32, bool, u32), FsError> {
        let cluster = if path == "/" {
            self.bpb.root_cluster
        } else {
            self.current_dir_cluster
        };

        let mut current_cluster = cluster;

        loop {
            let entries = self.read_cluster(current_cluster)?;

            for entry in entries.chunks(32) {
                if entry[0] == 0x00 {
                    return Err(FsError::NotFound);
                }
                if entry[0] == 0xE5 || entry[11] == 0x0F {
                    continue;
                }

                let name_bytes = &entry[0..11];
                let raw_name = String::from_utf8_lossy(name_bytes).into_owned();
                let name = raw_name.trim();

                info!("Checking entry name: '{}'", name);

                if name.eq_ignore_ascii_case(path) {
                    let cluster_low = u16::from_le_bytes([entry[26], entry[27]]) as u32;
                    let cluster_high = u16::from_le_bytes([entry[20], entry[21]]) as u32;
                    let start_cluster = (cluster_high << 16) | cluster_low;
                    let is_dir = (entry[11] & 0x10) != 0;
                    let size = u32::from_le_bytes([
                        entry[28], entry[29], entry[30], entry[31],
                    ]);
                    return Ok((start_cluster, is_dir, size));
                }
            }

            match self.get_next_cluster(current_cluster)? {
                Some(next) => current_cluster = next,
                None => break,
            }
        }

        Err(FsError::NotFound)
    }

    

    pub fn current_dir_cluster(&self) -> u32 {
        self.current_dir_cluster
    }

    pub fn cd_path(&mut self, path: &str) -> Result<(), FsError> {
        if path.is_empty() || path == "." {
            return Ok(());
        }

        if path == "/" {
            self.current_dir_cluster = self.bpb.root_cluster;
            return Ok(());
        }

        if path.contains('/') {
            return Err(FsError::NotFound);
        }

        let (entry_cluster, is_dir) = self.find_entry_in_dir(self.current_dir_cluster, path)?;

        if !is_dir {
            return Err(FsError::NotADirectory);
        }

        self.current_dir_cluster = entry_cluster;
        Ok(())
    }

    pub fn ls_path(&self, path: &str) -> Result<Vec<String>, FsError> {
        let start_cluster = if path.is_empty() || path == "." {
            self.current_dir_cluster
        } else if path == "/" {
            self.bpb.root_cluster
        } else if !path.contains('/') {
            let (entry_cluster, is_dir) = self.find_entry_in_dir(self.current_dir_cluster, path)?;

            if !is_dir {
                return Err(FsError::NotADirectory);
            }

            entry_cluster
        } else {
            return Err(FsError::NotFound);
        };

        let names = self.read_dir_names(start_cluster)?;
        Ok(names)
    }

    pub fn read_file(&self, path: &str) -> Result<Vec<u8>, FsError> {
        let (cluster, is_dir, file_size) = self.find_file_entry(path)?;
    
        if is_dir {
            return Err(FsError::NotAFile);
        }
    
        let mut data = Vec::new();
        let mut current_cluster = cluster;
    
        while let Some(cluster) = Some(current_cluster) {
            let mut chunk = self.read_cluster(cluster)?;
    
            data.append(&mut chunk);
    
            match self.get_next_cluster(cluster)? {
                Some(next) => current_cluster = next,
                None => break,
            }
        }
    
        // Tronquer à la taille réelle du fichier (dans l'entrée FAT)
        data.truncate(file_size as usize);
        Ok(data)
    }

    fn find_entry_in_dir(&self, dir_cluster: u32, name: &str) -> Result<(u32, bool), FsError> {
        let mut cluster = dir_cluster;

        loop {
            let entries = self.read_cluster(cluster)?;

            for entry in entries.chunks(32) {
                if entry[0] == 0x00 {
                    break;
                }
                if entry[0] == 0xE5 || entry[11] == 0x0F {
                    continue;
                }

                let entry_name_raw = &entry[0..11];
                let entry_name = String::from_utf8_lossy(entry_name_raw).trim().to_string();

                if entry_name.eq_ignore_ascii_case(name) {
                    let cluster_low = u16::from_le_bytes([entry[26], entry[27]]) as u32;
                    let cluster_high = u16::from_le_bytes([entry[20], entry[21]]) as u32;
                    let start_cluster = (cluster_high << 16) | cluster_low;
                    let is_dir = (entry[11] & 0x10) != 0;
                    return Ok((start_cluster, is_dir));
                }
            }

            match self.get_next_cluster(cluster)? {
                Some(next) => cluster = next,
                None => break,
            }
        }

        Err(FsError::NotFound)
    }

    fn read_dir_names(&self, dir_cluster: u32) -> Result<Vec<String>, FsError> {
        let mut names = Vec::new();
        let mut cluster = dir_cluster;

        loop {
            let entries = self.read_cluster(cluster)?;
            let mut end_of_dir = false;

            for entry in entries.chunks(32) {
                if entry[0] == 0x00 {
                    end_of_dir = true;
                    break;
                }
                if entry[0] == 0xE5 || entry[11] == 0x0F {
                    continue;
                }

                let name_bytes = &entry[0..11];
                let name = String::from_utf8_lossy(name_bytes).trim_end().to_string();
                if !name.is_empty() {
                    names.push(name);
                }
            }

            if end_of_dir {
                break;
            }

            match self.get_next_cluster(cluster)? {
                Some(next_cluster) => cluster = next_cluster,
                None => break,
            }
        }

        Ok(names)
    }

    fn get_next_cluster(&self, cluster: u32) -> Result<Option<u32>, FsError> {
        let fat_offset = cluster * 4;
        let bytes_per_sector = self.bpb.bytes_per_sector as u32;
        let fat_start_lba = self.bpb.reserved_sector_count as u32;

        let sector = fat_start_lba + (fat_offset / bytes_per_sector);
        let offset = (fat_offset % bytes_per_sector) as usize;

        let mut buf = vec![0u8; bytes_per_sector as usize];
        self.dev
            .read_sectors(sector as u64, 1, &mut buf)
            .map_err(FsError::Device)?;

        let entry = u32::from_le_bytes([
            buf[offset],
            buf[offset + 1],
            buf[offset + 2],
            buf[offset + 3],
        ]);

        match entry {
            0x0000_0000 => Err(FsError::NotFound),
            0x0FFF_FFF7 => Err(FsError::NotFound),
            0x0FFF_FFF8..=0x0FFF_FFFF => Ok(None),
            next => Ok(Some(next)),
        }
    }

    fn read_cluster(&self, cluster: u32) -> Result<Vec<u8>, FsError> {
        let sectors_per_cluster = self.bpb.sectors_per_cluster as u32;
        let bytes_per_sector = self.bpb.bytes_per_sector as usize;
        let cluster_size = sectors_per_cluster * bytes_per_sector as u32;

        let mut buffer = vec![0u8; cluster_size as usize];
        let first_sector = self.first_sector_of_cluster(cluster);

        for i in 0..sectors_per_cluster {
            let sector_index = first_sector + i;
            let offset = (i * bytes_per_sector as u32) as usize;

            self.dev
                .read_sectors(sector_index as u64, 1, &mut buffer[offset..offset + bytes_per_sector])
                .map_err(FsError::Device)?;
        }

        Ok(buffer)
    }

    fn first_sector_of_cluster(&self, cluster: u32) -> u32 {
        let data_start = self.bpb.reserved_sector_count as u32
            + (self.bpb.num_fats as u32 * self.bpb.sector_per_fat);
        data_start + ((cluster - 2) * self.bpb.sectors_per_cluster as u32)
    }
}