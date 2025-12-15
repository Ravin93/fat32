extern crate alloc;
use log::info;
use alloc::vec::Vec;
use alloc::vec;
use alloc::string::{String, ToString};

use crate::bpb::{Bpb, read_from_device};
use crate::device::{BlockDevice, DeviceError};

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
        Ok(Self {
            dev,
            current_dir_cluster: bpb.root_cluster,
            bpb,
        })
    }

    pub fn current_dir_cluster(&self) -> u32 {
        self.current_dir_cluster
    }

    /* =========================
     *  CD / LS
     * ========================= */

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

        let (cluster, is_dir) =
            self.find_entry_in_dir(self.current_dir_cluster, path)?;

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
            let (c, is_dir) =
                self.find_entry_in_dir(self.current_dir_cluster, path)?;
            if !is_dir {
                return Err(FsError::NotADirectory);
            }
            c
        } else {
            return Err(FsError::NotFound);
        };

        self.read_dir_names(cluster)
    }

    /* =========================
     *  READ FILE
     * ========================= */

    pub fn read_file(&self, name: &str) -> Result<Vec<u8>, FsError> {
        let (start_cluster, is_dir, size) =
            self.find_file_entry(name)?;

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

    /* =========================
     *  DIRECTORY HELPERS
     * ========================= */

     fn find_file_entry(
        &self,
        name: &str,
    ) -> Result<(u32, bool, u32), FsError> {
        // Gestion chemin absolu simple : "/FILE.TXT"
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
                log::info!("ENTRY: {:?}", short);

                if short.eq_ignore_ascii_case(target_name) {
                    let lo = u16::from_le_bytes([entry[26], entry[27]]) as u32;
                    let hi = u16::from_le_bytes([entry[20], entry[21]]) as u32;
                    let start = (hi << 16) | lo;
                    let is_dir = entry[11] & 0x10 != 0;
                    let size = u32::from_le_bytes([
                        entry[28], entry[29], entry[30], entry[31],
                    ]);
                    info!("MATCH FOUND: {:?} == {:?}", short, target_name);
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

    fn find_entry_in_dir(
        &self,
        dir_cluster: u32,
        name: &str,
    ) -> Result<(u32, bool), FsError> {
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

                let name = short_name_to_string(entry);
                if !name.is_empty() {
                    names.push(name);
                }
            }

            match self.get_next_cluster(cluster)? {
                Some(n) => cluster = n,
                None => break,
            }
        }

        Ok(names)
    }

    /* =========================
     *  FAT / CLUSTERS
     * ========================= */

    fn get_next_cluster(&self, cluster: u32) -> Result<Option<u32>, FsError> {
        let fat_offset = cluster * 4;
        let bps = self.bpb.bytes_per_sector as u32;
        let fat_start = self.bpb.reserved_sector_count as u32;

        let sector = fat_start + fat_offset / bps;
        let offset = (fat_offset % bps) as usize;

        let mut buf = vec![0u8; bps as usize];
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
            self.dev
                .read_sectors(
                    (first + i) as u64,
                    1,
                    &mut buf[off..off + bps],
                )
                .map_err(FsError::Device)?;
        }

        Ok(buf)
    }

    fn first_sector_of_cluster(&self, cluster: u32) -> u32 {
        let data_start = self.bpb.reserved_sector_count as u32
            + self.bpb.num_fats as u32 * self.bpb.sector_per_fat;
        data_start + (cluster - 2) * self.bpb.sectors_per_cluster as u32
    }
}

/* =========================
 *  NAME HELPERS
 * ========================= */

fn matches_short_name(entry: &[u8], target: &str) -> bool {
    short_name_to_string(entry).eq_ignore_ascii_case(target)
}

fn short_name_to_string(entry: &[u8]) -> String {
    let name_cow = alloc::string::String::from_utf8_lossy(&entry[0..8]);
    let ext_cow  = alloc::string::String::from_utf8_lossy(&entry[8..11]);

    let name = name_cow.trim_end();
    let ext  = ext_cow.trim_end();

    if ext.is_empty() {
        name.to_string()
    } else {
        alloc::format!("{}.{}", name, ext)
    }
}