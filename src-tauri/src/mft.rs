//! Fast Space map scan: reads the NTFS Master File Table (MFT) straight off the drive,
//! the way WizTree does. Every file and folder on an NTFS drive has one small record in
//! the MFT holding its name, its parent folder and its size, so reading that one table in
//! big chunks is far faster than asking Windows about each file.
//!
//! Read only: the drive is opened for reading and nothing is ever written.
//! Anything unexpected (not NTFS, an odd layout, a read error) returns Err and the
//! caller falls back to the normal folder walk.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};

/// One file or folder found in the MFT.
pub struct Item {
    /// MFT record number (the root folder is 5).
    pub rec: u32,
    pub parent: u32,
    pub name: String,
    /// Logical size of the file's main data (what Explorer shows as "Size").
    pub size: u64,
    pub dir: bool,
}

const ROOT: u32 = 5;
/// Records below this are NTFS's own system files ($MFT, $Bitmap, ...), except the root.
const FIRST_USER: u32 = 24;
const ATTR_STD_INFO: u32 = 0x10;
const ATTR_LIST: u32 = 0x20;
const ATTR_FILE_NAME: u32 = 0x30;
const ATTR_DATA: u32 = 0x80;
const ATTR_REPARSE: u32 = 0xC0;
const ATTR_END: u32 = 0xFFFF_FFFF;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const TAG_MOUNT_POINT: u32 = 0xA000_0003; // junctions
const TAG_SYMLINK: u32 = 0xA000_000C;
const CHUNK: usize = 4 << 20;

fn u16le(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u32le(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
fn u64le(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

/// Reads a drive (or a disk image) at sector-aligned offsets into an aligned buffer, which
/// raw Windows volume handles require.
struct Vol<R> {
    r: R,
    sector: usize,
    buf: Vec<u8>,
}

impl<R: Read + Seek> Vol<R> {
    fn read_at(&mut self, off: u64, len: usize) -> Result<&[u8], String> {
        let s = self.sector as u64;
        let start = off / s * s;
        let skip = (off - start) as usize;
        let want = (skip + len).div_ceil(self.sector) * self.sector;
        if self.buf.len() < want + 4096 {
            self.buf = vec![0u8; want + 4096];
        }
        let pad = self.buf.as_ptr().align_offset(4096);
        let b = &mut self.buf[pad..pad + want];
        self.r.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
        self.r.read_exact(b).map_err(|e| format!("Couldn't read the drive: {e}"))?;
        Ok(&self.buf[pad + skip..pad + skip + len])
    }
}

/// Undo NTFS's "update sequence" protection: the last two bytes of every 512-byte block
/// were swapped out for a check value when the record was written. False if torn.
fn fixup(rec: &mut [u8]) -> bool {
    let (Some(off), Some(cnt)) = (u16le(rec, 4), u16le(rec, 6)) else { return false };
    let (off, cnt) = (off as usize, cnt as usize);
    if cnt < 2 || off + cnt * 2 > rec.len() || (cnt - 1) * 512 > rec.len() {
        return false;
    }
    let usn = [rec[off], rec[off + 1]];
    for i in 1..cnt {
        let end = i * 512 - 2;
        if rec[end..end + 2] != usn {
            return false;
        }
        rec[end] = rec[off + 2 * i];
        rec[end + 1] = rec[off + 2 * i + 1];
    }
    true
}

/// Data runs of a non-resident attribute: (first cluster, cluster count). A sparse run
/// has no cluster and is returned as None.
fn data_runs(b: &[u8]) -> Option<Vec<(Option<u64>, u64)>> {
    let mut out = Vec::new();
    let (mut p, mut lcn) = (0usize, 0i64);
    loop {
        let h = *b.get(p)?;
        if h == 0 {
            return Some(out);
        }
        let (ln, on) = ((h & 0x0F) as usize, (h >> 4) as usize);
        if ln == 0 || ln > 8 || on > 8 {
            return None;
        }
        let mut len = 0u64;
        for i in 0..ln {
            len |= (*b.get(p + 1 + i)? as u64) << (8 * i);
        }
        let run = if on == 0 {
            None
        } else {
            let mut d = 0i64;
            for i in 0..on {
                d |= (*b.get(p + 1 + ln + i)? as i64) << (8 * i);
            }
            if on < 8 && d & (1 << (8 * on - 1)) != 0 {
                d -= 1 << (8 * on); // sign extend
            }
            lcn += d;
            if lcn < 0 {
                return None;
            }
            Some(lcn as u64)
        };
        out.push((run, len));
        p += 1 + ln + on;
    }
}

/// The parts of one MFT record the scan cares about.
#[derive(Default)]
struct Parsed {
    /// (parent record, name, namespace)
    name: Option<(u32, String, u8)>,
    size: Option<u64>,
    has_list: bool,
    reparse_flag: bool,
    reparse_tag: Option<u32>,
    /// Unnamed $DATA of $MFT itself: its runs and real size.
    mft_runs: Option<(Vec<(Option<u64>, u64)>, u64)>,
}

fn parse_attrs(rec: &[u8], want_runs: bool) -> Option<Parsed> {
    let mut out = Parsed::default();
    let mut p = u16le(rec, 0x14)? as usize;
    loop {
        let typ = u32le(rec, p)?;
        if typ == ATTR_END {
            return Some(out);
        }
        let alen = u32le(rec, p + 4)? as usize;
        if alen < 0x18 || p + alen > rec.len() {
            return None;
        }
        let a = &rec[p..p + alen];
        let non_res = a[8] != 0;
        let name_len = a[9];
        let content = || -> Option<&[u8]> {
            let (cl, co) = (u32le(a, 0x10)? as usize, u16le(a, 0x14)? as usize);
            a.get(co..co + cl)
        };
        match typ {
            ATTR_STD_INFO if !non_res => {
                if let Some(c) = content() {
                    out.reparse_flag = u32le(c, 0x20).unwrap_or(0) & FILE_ATTRIBUTE_REPARSE_POINT != 0;
                }
            }
            ATTR_LIST => out.has_list = true,
            ATTR_FILE_NAME if !non_res => {
                if let Some(c) = content() {
                    let parent = (u64le(c, 0)? & 0xFFFF_FFFF_FFFF) as u32;
                    let n = *c.get(0x40)? as usize;
                    let ns = *c.get(0x41)?;
                    let units: Vec<u16> = c.get(0x42..0x42 + n * 2)?.chunks_exact(2).map(|x| u16::from_le_bytes([x[0], x[1]])).collect();
                    let name = String::from_utf16_lossy(&units);
                    // Prefer the long name: namespace 2 is the old 8.3 DOS alias.
                    let better = match &out.name {
                        None => true,
                        Some((_, _, old)) => *old == 2 && ns != 2,
                    };
                    if better {
                        out.name = Some((parent, name, ns));
                    }
                }
            }
            ATTR_DATA if name_len == 0 => {
                if !non_res {
                    out.size = Some(u32le(a, 0x10)? as u64);
                } else if u64le(a, 0x10)? == 0 {
                    // Only the first piece (starting at cluster 0) holds the sizes.
                    let real = u64le(a, 0x30)?;
                    out.size = Some(real);
                    if want_runs {
                        let ro = u16le(a, 0x20)? as usize;
                        out.mft_runs = Some((data_runs(a.get(ro..)?)?, real));
                    }
                }
            }
            ATTR_REPARSE if !non_res => {
                if let Some(c) = content() {
                    out.reparse_tag = u32le(c, 0);
                }
            }
            _ => {}
        }
        p += alen;
    }
}

/// Read every file and folder on an NTFS volume. `item` gets each one (in MFT order, so
/// a file can come before its folder). `progress(done, total)` is called now and then and
/// returns false to stop early. Returns Ok(true) when it was stopped.
pub fn scan<R: Read + Seek>(
    r: R,
    mut item: impl FnMut(Item),
    mut progress: impl FnMut(u64, u64) -> bool,
) -> Result<bool, String> {
    let mut vol = Vol { r, sector: 512, buf: Vec::new() };
    let boot = vol.read_at(0, 512)?.to_vec();
    if &boot[3..11] != b"NTFS    " {
        return Err("Not an NTFS drive".into());
    }
    let sector = u16le(&boot, 0x0B).unwrap_or(0) as usize;
    let spc = boot[0x0D] as usize;
    if !(512..=4096).contains(&sector) || !sector.is_power_of_two() || spc == 0 {
        return Err("Unusual NTFS layout".into());
    }
    // Sectors per cluster above 128 are stored as a negative power of two.
    let cluster = if spc > 0x80 { sector << (256 - spc) } else { sector * spc } as u64;
    let mft_lcn = u64le(&boot, 0x30).unwrap_or(0);
    let cpr = boot[0x40] as i8;
    let rec_size = if cpr > 0 { cpr as u64 * cluster } else { 1u64 << (-(cpr as i32)) } as usize;
    if !(512..=65536).contains(&rec_size) || !rec_size.is_power_of_two() {
        return Err("Unusual NTFS layout".into());
    }
    vol.sector = sector;

    // Record 0 is $MFT itself: its $DATA says where the rest of the table lives.
    let mut r0 = vol.read_at(mft_lcn * cluster, rec_size)?.to_vec();
    if &r0[0..4] != b"FILE" || !fixup(&mut r0) {
        return Err("Couldn't read the file table".into());
    }
    let p0 = parse_attrs(&r0, true).ok_or("Couldn't read the file table")?;
    if p0.has_list {
        // A very fragmented table spills its map into more records. Rare; use the slow scan.
        return Err("The file table is split up".into());
    }
    let (runs, mft_size) = p0.mft_runs.ok_or("Couldn't read the file table")?;
    let total = mft_size / rec_size as u64;

    // Files whose size lives in an extension record (very fragmented or many attributes).
    let mut ext_size: HashMap<u32, u64> = HashMap::new();
    let mut pending: Vec<Item> = Vec::new();
    let mut carry: Vec<u8> = Vec::new();
    let mut idx: u64 = 0;

    let mut handle = |rec: &mut [u8], n: u64, item: &mut dyn FnMut(Item)| {
        if &rec[0..4] != b"FILE" || !fixup(rec) {
            return;
        }
        let flags = u16le(rec, 0x16).unwrap_or(0);
        if flags & 1 == 0 {
            return; // not in use (deleted)
        }
        let base = (u64le(rec, 0x20).unwrap_or(0) & 0xFFFF_FFFF_FFFF) as u32;
        let Some(pa) = parse_attrs(rec, false) else { return };
        if base != 0 {
            if let Some(s) = pa.size {
                ext_size.insert(base, s);
            }
            return;
        }
        let n = n as u32;
        if n < FIRST_USER && n != ROOT {
            return;
        }
        if pa.reparse_flag && matches!(pa.reparse_tag, Some(TAG_MOUNT_POINT) | Some(TAG_SYMLINK)) {
            return; // junctions and links: never followed, never counted (same as the walk)
        }
        let Some((parent, name, _)) = pa.name else { return };
        let dir = flags & 2 != 0;
        let it = Item { rec: n, parent, name, size: if dir { 0 } else { pa.size.unwrap_or(0) }, dir };
        if !dir && pa.size.is_none() && pa.has_list {
            pending.push(it);
        } else {
            item(it);
        }
    };

    'runs: for (lcn, clusters) in runs {
        let mut off = 0u64;
        let len = clusters * cluster;
        while off < len {
            if idx >= total {
                break 'runs;
            }
            let take = (len - off).min(CHUNK as u64) as usize;
            let data: Vec<u8> = match lcn {
                Some(l) => vol.read_at(l * cluster + off, take)?.to_vec(),
                None => vec![0u8; take],
            };
            off += take as u64;
            carry.extend_from_slice(&data);
            let whole = carry.len() / rec_size * rec_size;
            for rec in carry[..whole].chunks_exact_mut(rec_size) {
                if idx < total {
                    handle(rec, idx, &mut item);
                }
                idx += 1;
            }
            carry.drain(..whole);
            if !progress(idx.min(total), total) {
                return Ok(true);
            }
        }
    }
    for mut it in pending {
        it.size = ext_size.get(&it.rec).copied().unwrap_or(0);
        item(it);
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_decode() {
        // 0x21: 1 length byte, 2 offset bytes. Second run goes backwards (negative offset).
        let b = [0x21, 0x10, 0x00, 0x01, 0x21, 0x08, 0x00, 0xFF, 0x01, 0x08, 0x00];
        let r = data_runs(&b).unwrap();
        assert_eq!(r, vec![(Some(0x100), 0x10), (Some(0x100 - 0x100), 0x08), (None, 0x08)]);
    }

    #[test]
    fn fixup_checks_and_restores() {
        let mut rec = vec![0u8; 1024];
        rec[4] = 0x30; // update sequence at 0x30, 3 entries
        rec[6] = 3;
        rec[0x30] = 0xAB;
        rec[0x31] = 0xCD;
        rec[0x32] = 1;
        rec[0x33] = 2;
        rec[0x34] = 3;
        rec[0x35] = 4;
        rec[510] = 0xAB;
        rec[511] = 0xCD;
        rec[1022] = 0xAB;
        rec[1023] = 0xCD;
        assert!(fixup(&mut rec));
        assert_eq!(&rec[510..512], &[1, 2]);
        assert_eq!(&rec[1022..1024], &[3, 4]);
        rec[510] = 0; // torn write
        rec[0x30] = 0xAB;
        assert!(!fixup(&mut rec));
    }

    // ---- a tiny hand-built NTFS volume ----
    const REC: usize = 1024;

    fn attr(typ: u32, content: &[u8]) -> Vec<u8> {
        let len = (0x18 + content.len()).div_ceil(8) * 8;
        let mut a = vec![0u8; len];
        a[0..4].copy_from_slice(&typ.to_le_bytes());
        a[4..8].copy_from_slice(&(len as u32).to_le_bytes());
        a[0x10..0x14].copy_from_slice(&(content.len() as u32).to_le_bytes());
        a[0x14..0x16].copy_from_slice(&0x18u16.to_le_bytes());
        a[0x18..0x18 + content.len()].copy_from_slice(content);
        a
    }
    fn nonres_data(real: u64, runs: &[u8]) -> Vec<u8> {
        let len = (0x40 + runs.len()).div_ceil(8) * 8;
        let mut a = vec![0u8; len];
        a[0..4].copy_from_slice(&ATTR_DATA.to_le_bytes());
        a[4..8].copy_from_slice(&(len as u32).to_le_bytes());
        a[8] = 1;
        a[0x20..0x22].copy_from_slice(&0x40u16.to_le_bytes());
        a[0x28..0x30].copy_from_slice(&real.to_le_bytes());
        a[0x30..0x38].copy_from_slice(&real.to_le_bytes());
        a[0x40..0x40 + runs.len()].copy_from_slice(runs);
        a
    }
    fn fname(parent: u32, name: &str, ns: u8) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().collect();
        let mut c = vec![0u8; 0x42];
        c[0..8].copy_from_slice(&(parent as u64 | 1 << 48).to_le_bytes());
        c[0x40] = units.len() as u8;
        c[0x41] = ns;
        for u in units {
            c.extend_from_slice(&u.to_le_bytes());
        }
        attr(ATTR_FILE_NAME, &c)
    }
    fn record(flags: u16, base: u32, attrs: &[Vec<u8>]) -> Vec<u8> {
        let mut r = vec![0u8; REC];
        r[0..4].copy_from_slice(b"FILE");
        r[4] = 0x30;
        r[6] = 3;
        r[0x14] = 0x38;
        r[0x16..0x18].copy_from_slice(&flags.to_le_bytes());
        if base != 0 {
            r[0x20..0x28].copy_from_slice(&(base as u64 | 1 << 48).to_le_bytes());
        }
        let mut p = 0x38;
        for a in attrs {
            r[p..p + a.len()].copy_from_slice(a);
            p += a.len();
        }
        r[p..p + 4].copy_from_slice(&ATTR_END.to_le_bytes());
        // Protect it the way NTFS does: check value at the end of each 512-byte block.
        r[0x30] = 7;
        for i in 1..3 {
            let end = i * 512 - 2;
            r[0x30 + 2 * i] = r[end];
            r[0x30 + 2 * i + 1] = r[end + 1];
            r[end] = 7;
            r[end + 1] = 0;
        }
        r
    }

    #[test]
    fn hand_built_volume() {
        const RECS: usize = 32;
        let mut vol = vec![0u8; 4096 + RECS * REC];
        vol[3..11].copy_from_slice(b"NTFS    ");
        vol[0x0B..0x0D].copy_from_slice(&512u16.to_le_bytes());
        vol[0x0D] = 8; // 4 KB clusters
        vol[0x30..0x38].copy_from_slice(&1u64.to_le_bytes()); // file table at cluster 1
        vol[0x40] = 0xF6; // -10: 1 KB records
        let mut recs: Vec<Vec<u8>> = vec![Vec::new(); RECS];
        // $MFT: 8 clusters starting at cluster 1
        recs[0] = record(1, 0, &[fname(5, "$MFT", 3), nonres_data((RECS * REC) as u64, &[0x11, 8, 1, 0])]);
        recs[3] = record(1, 0, &[fname(5, "$Volume", 3), attr(ATTR_DATA, &[])]);
        recs[5] = record(3, 0, &[fname(5, ".", 3)]);
        recs[24] = record(3, 0, &[fname(5, "Folder", 1)]);
        recs[25] = record(1, 0, &[fname(24, "a.txt", 3), attr(ATTR_DATA, &[1; 10])]);
        // Size lives in extension record 27.
        recs[26] = record(1, 0, &[attr(ATTR_LIST, &[0; 8]), fname(24, "big.bin", 3)]);
        recs[27] = record(1, 26, &[nonres_data(5_000_000, &[0x11, 1, 9, 0])]);
        recs[28] = record(0, 0, &[fname(24, "deleted.txt", 3), attr(ATTR_DATA, &[1; 50])]);
        // A junction: reparse flag in standard info plus a mount point tag.
        let mut si = vec![0u8; 0x48];
        si[0x20..0x24].copy_from_slice(&FILE_ATTRIBUTE_REPARSE_POINT.to_le_bytes());
        recs[29] = record(3, 0, &[attr(ATTR_STD_INFO, &si), fname(5, "Junction", 3), attr(ATTR_REPARSE, &TAG_MOUNT_POINT.to_le_bytes())]);
        // The 8.3 alias comes first; the long name must win.
        recs[30] = record(1, 0, &[fname(24, "LONGFI~1.TXT", 2), fname(24, "Long file name.txt", 1), attr(ATTR_DATA, &[2; 3])]);
        recs[31] = vec![0xEE; REC]; // garbage
        for (i, r) in recs.iter().enumerate() {
            if !r.is_empty() {
                vol[4096 + i * REC..4096 + (i + 1) * REC].copy_from_slice(r);
            }
        }
        let mut got = Vec::new();
        let stopped = scan(std::io::Cursor::new(vol), |it| got.push((it.rec, it.parent, it.name, it.size, it.dir)), |_, _| true).unwrap();
        assert!(!stopped);
        got.sort();
        assert_eq!(
            got,
            vec![
                (5, 5, ".".to_string(), 0, true),
                (24, 5, "Folder".to_string(), 0, true),
                (25, 24, "a.txt".to_string(), 10, false),
                (26, 24, "big.bin".to_string(), 5_000_000, false),
                (30, 24, "Long file name.txt".to_string(), 3, false),
            ]
        );
    }

    #[test]
    fn not_ntfs() {
        let vol = vec![0u8; 8192];
        assert!(scan(std::io::Cursor::new(vol), |_| {}, |_, _| true).is_err());
    }
}
