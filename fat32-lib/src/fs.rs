extern crate alloc;
use alloc::vec::Vec;
use alloc::vec;
use alloc::string::{String, ToString};
use crate::device::{BlockDevice, DeviceError, BlockDeviceWrite};
use crate::bpb::{Bpb, read_from_device};
use crate::dir_entry::{make_short_name};

#[derive(Debug)]
pub enum FsError {
    Device(DeviceError),
    NotFat,
    NotFound,
    NotAFile,
    NotADirectory,
}

pub struct Fat<'a, D: BlockDevice + BlockDeviceWrite> {
    dev: &'a D,
    pub bpb: Bpb,
    current_dir_cluster: u32,
}

impl<'a, D: BlockDevice + BlockDeviceWrite> Fat<'a, D> {
    pub fn new(dev: &'a D) -> Result<Self, FsError> {
        let bpb = read_from_device(dev).map_err(FsError::Device)?;
        Ok(Self {
            dev,
            current_dir_cluster: bpb.root_cluster,
            bpb,
        })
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

        let (cluster, is_dir) = self.find_entry_in_dir(self.current_dir_cluster, path)?;
        if !is_dir {
            return Err(FsError::NotADirectory);
        }

        self.current_dir_cluster = cluster;
        Ok(())
    }

    pub fn ls_path(&self, path: &str) -> Result<Vec<String>, FsError> {
        let cluster = if path.is_empty() || path == "." {
            self.current_dir_cluster
        } else if path == "/" {
            self.bpb.root_cluster
        } else if !path.contains('/') {
            let (c, is_dir) = self.find_entry_in_dir(self.current_dir_cluster, path)?;
            if !is_dir {
                return Err(FsError::NotADirectory);
            }
            c
        } else {
            return Err(FsError::NotFound);
        };

        self.read_dir_names(cluster)
    }

    pub fn read_file(&self, name: &str) -> Result<Vec<u8>, FsError> {
        let (start_cluster, is_dir, size) = self.find_file_entry(name)?;
        if is_dir {
            return Err(FsError::NotAFile);
        }

        let mut data = Vec::new();
        let mut cluster = start_cluster;

        loop {
            let mut chunk = self.read_cluster(cluster)?;
            data.append(&mut chunk);

            match self.get_next_cluster(cluster)? {
                Some(next) => cluster = next,
                None => break,
            }
        }

        data.truncate(size as usize);
        Ok(data)
    }

    fn find_file_entry(&self, name: &str) -> Result<(u32, bool, u32), FsError> {
        let (mut cluster, target_name) = if name.starts_with('/') {
            if name == "/" {
                return Err(FsError::NotAFile);
            }
            (self.bpb.root_cluster, &name[1..])
        } else {
            (self.current_dir_cluster, name)
        };

        loop {
            let buf = self.read_cluster(cluster)?;

            for entry in buf.chunks(32) {
                if entry[0] == 0x00 {
                    return Err(FsError::NotFound);
                }
                if entry[0] == 0xE5 || entry[11] == 0x0F {
                    continue;
                }

                let short = short_name_to_string(entry);
                if short.eq_ignore_ascii_case(target_name) {
                    let lo = u16::from_le_bytes([entry[26], entry[27]]) as u32;
                    let hi = u16::from_le_bytes([entry[20], entry[21]]) as u32;
                    let start = (hi << 16) | lo;
                    let is_dir = entry[11] & 0x10 != 0;
                    let size = u32::from_le_bytes([
                        entry[28], entry[29], entry[30], entry[31],
                    ]);
                    return Ok((start, is_dir, size));
                }
            }

            match self.get_next_cluster(cluster)? {
                Some(n) => cluster = n,
                None => break,
            }
        }

        Err(FsError::NotFound)
    }

    fn find_entry_in_dir(&self, dir_cluster: u32, name: &str) -> Result<(u32, bool), FsError> {
        let mut cluster = dir_cluster;

        loop {
            let buf = self.read_cluster(cluster)?;

            for entry in buf.chunks(32) {
                if entry[0] == 0x00 {
                    return Err(FsError::NotFound);
                }
                if entry[0] == 0xE5 || entry[11] == 0x0F {
                    continue;
                }

                if matches_short_name(entry, name) {
                    let lo = u16::from_le_bytes([entry[26], entry[27]]) as u32;
                    let hi = u16::from_le_bytes([entry[20], entry[21]]) as u32;
                    let start = (hi << 16) | lo;
                    let is_dir = entry[11] & 0x10 != 0;
                    return Ok((start, is_dir));
                }
            }

            match self.get_next_cluster(cluster)? {
                Some(n) => cluster = n,
                None => break,
            }
        }

        Err(FsError::NotFound)
    }

    fn read_dir_names(&self, dir_cluster: u32) -> Result<Vec<String>, FsError> {
        let mut names = Vec::new();
        let mut cluster = dir_cluster;

        loop {
            let buf = self.read_cluster(cluster)?;

            for entry in buf.chunks(32) {
                if entry[0] == 0x00 {
                    return Ok(names);
                }
                if entry[0] == 0xE5 || entry[11] == 0x0F {
                    continue;
                }

                let name = format_short_name(entry);
                names.push(name);
            }

            match self.get_next_cluster(cluster)? {
                Some(n) => cluster = n,
                None => break,
            }
        }

        Ok(names)
    }

    fn get_next_cluster(&self, cluster: u32) -> Result<Option<u32>, FsError> {
        let fat_offset = cluster * 4;
        let bps = self.bpb.bytes_per_sector as u32;
        let fat_start = self.bpb.reserved_sector_count as u32;

        let sector = fat_start + fat_offset / bps;
        let offset = (fat_offset % bps) as usize;

        let mut buf = vec![0u8; bps as usize];
        self.dev.read_sectors(sector as u64, 1, &mut buf).map_err(FsError::Device)?;

        let entry = u32::from_le_bytes([
            buf[offset],
            buf[offset + 1],
            buf[offset + 2],
            buf[offset + 3],
        ]);

        match entry {
            0x0FFF_FFF8..=0x0FFF_FFFF => Ok(None),
            0 => Err(FsError::NotFound),
            v => Ok(Some(v)),
        }
    }

    fn read_cluster(&self, cluster: u32) -> Result<Vec<u8>, FsError> {
        let spc = self.bpb.sectors_per_cluster as u32;
        let bps = self.bpb.bytes_per_sector as usize;

        let mut buf = vec![0u8; (spc as usize) * bps];
        let first = self.first_sector_of_cluster(cluster);

        for i in 0..spc {
            let off = (i as usize) * bps;
            self.dev.read_sectors((first + i) as u64, 1, &mut buf[off..off + bps])
                .map_err(FsError::Device)?;
        }

        Ok(buf)
    }

    fn first_sector_of_cluster(&self, cluster: u32) -> u32 {
        let data_start = self.bpb.reserved_sector_count as u32
            + self.bpb.num_fats as u32 * self.bpb.sector_per_fat;
        data_start + (cluster - 2) * self.bpb.sectors_per_cluster as u32
    }

    fn write_fat_entry(&self, cluster: u32, value: u32) -> Result<(), FsError> {
        let bps = self.bpb.bytes_per_sector as usize;
        let fat_start = self.bpb.reserved_sector_count as u64;
        let fat_offset = cluster * 4;

        let sector = fat_start + (fat_offset / bps as u32) as u64;
        let offset_in_sector = (fat_offset % bps as u32) as usize;

        let mut buf = vec![0u8; bps];
        self.dev.read_sectors(sector, 1, &mut buf).map_err(FsError::Device)?;

        buf[offset_in_sector..offset_in_sector + 4].copy_from_slice(&value.to_le_bytes());
        self.dev.write_sector(sector, &buf).map_err(FsError::Device)
    }

    fn write_dir_entry(&self, dir_cluster: u32, new_entry: &[u8; 32]) -> Result<(), FsError> {
        let mut cluster = dir_cluster;

        loop {
            let mut buf = self.read_cluster(cluster)?;

            for (i, entry) in buf.chunks_mut(32).enumerate() {
                if entry[0] == 0x00 || entry[0] == 0xE5 {
                    entry.copy_from_slice(new_entry);

                    let sector_index = i * 32 / self.bpb.bytes_per_sector as usize;
                    let sector_offset = (i * 32) % self.bpb.bytes_per_sector as usize;
                    let lba = self.first_sector_of_cluster(cluster) + sector_index as u32;

                    let mut sector_buf = vec![0u8; self.bpb.bytes_per_sector as usize];
                    self.dev.read_sectors(lba as u64, 1, &mut sector_buf).map_err(FsError::Device)?;
                    sector_buf[sector_offset..sector_offset + 32].copy_from_slice(new_entry);
                    self.dev.write_sector(lba as u64, &sector_buf).map_err(FsError::Device)?;

                    return Ok(());
                }
            }

            match self.get_next_cluster(cluster)? {
                Some(next) => cluster = next,
                None => return Err(FsError::NotFound),
            }
        }
    }

    fn alloc_cluster(&self) -> Result<u32, FsError> {
        let bytes_per_sector = self.bpb.bytes_per_sector as usize;
        let fat_start = self.bpb.reserved_sector_count as u64;
        let total_entries = self.bpb.sector_per_fat * self.bpb.bytes_per_sector as u32 / 4;
        let mut buf = vec![0u8; bytes_per_sector];

        for cluster in 2..total_entries {
            let offset = cluster * 4;
            let sector = fat_start + (offset / bytes_per_sector as u32) as u64;
            let offset_in_sector = (offset % bytes_per_sector as u32) as usize;

            self.dev.read_sectors(sector, 1, &mut buf).map_err(FsError::Device)?;

            let entry = u32::from_le_bytes([
                buf[offset_in_sector],
                buf[offset_in_sector + 1],
                buf[offset_in_sector + 2],
                buf[offset_in_sector + 3],
            ]);

            if entry == 0x0000_0000 {
                return Ok(cluster);
            }
        }

        Err(FsError::NotFound)
    }

    pub fn mkdir(&mut self, name: &str) -> Result<(), FsError> {
        // 1. Refuser noms complexes pour l’instant
        if name.contains('/') {
            return Err(FsError::NotFound);
        }
    
        // 2. Encoder nom court FAT
        let short_name = make_short_name(name)?;
    
        // 3. Vérifier qu’il n’existe pas déjà
        if self.find_entry_in_dir(self.current_dir_cluster, name).is_ok() {
            return Err(FsError::NotFound);
        }
    
        // 4. Allouer un cluster
        let new_cluster = self.alloc_cluster()?;
    
        // 5. Initialiser le cluster (vide)
        self.clear_cluster(new_cluster)?;
    
        // 6. Créer l’entrée de répertoire
        let mut entry = [0u8; 32];
        entry[0..11].copy_from_slice(&short_name);
        entry[11] = 0x10; // DIRECTORY
    
        // cluster high / low
        entry[20..22].copy_from_slice(&((new_cluster >> 16) as u16).to_le_bytes());
        entry[26..28].copy_from_slice(&(new_cluster as u16).to_le_bytes());
    
        // 7. Écrire l’entrée dans le répertoire courant
        self.write_dir_entry(self.current_dir_cluster, &entry)?;
    
        Ok(())
    }


    fn clear_cluster(&self, cluster: u32) -> Result<(), FsError> {
        let spc = self.bpb.sectors_per_cluster as u32;
        let bps = self.bpb.bytes_per_sector as usize;
        let first = self.first_sector_of_cluster(cluster);
    
        let zero_sector = vec![0u8; bps];
    
        for i in 0..spc {
            let lba = first + i;
            self.dev.write_sector(lba as u64, &zero_sector).map_err(FsError::Device)?;
        }
    
        // Écris la fin de cluster (EOC) dans la FAT
        self.write_fat_entry(cluster, 0x0FFF_FFFF)?;
        Ok(())
    }
}

fn format_short_name(entry: &[u8]) -> String {
    let name = core::str::from_utf8(&entry[0..8]).unwrap().trim_end();
    let ext  = core::str::from_utf8(&entry[8..11]).unwrap().trim_end();

    if ext.is_empty() {
        name.to_string()
    } else {
        alloc::format!("{}.{}", name, ext)
    }
}

fn short_name_to_string(entry: &[u8]) -> String {
    let name = core::str::from_utf8(&entry[0..8]).unwrap().trim_end_matches(|c| c == '\0' || c == ' ');
    let ext  = core::str::from_utf8(&entry[8..11]).unwrap().trim_end_matches(|c| c == '\0' || c == ' ');

    if ext.is_empty() {
        name.to_string()
    } else {
        alloc::format!("{}.{}", name, ext)
    }
}
fn matches_short_name(entry: &[u8], target: &str) -> bool {
    let short = short_name_to_string(entry);
    short.eq_ignore_ascii_case(target)
}