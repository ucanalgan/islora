//! Stored ZIP headers for streaming file contents without buffering the archive.

use std::collections::{BTreeMap, BTreeSet};

const LOCAL_LEN: usize = 30;
const CENTRAL_LEN: usize = 46;
const END_LEN: usize = 22;
const ZIP64_END_LEN: usize = 56;
const LOCATOR_LEN: usize = 20;
const LIMIT_32: u64 = u32::MAX as u64;
const UTF8: u16 = 1 << 11;
const DESCRIPTOR: u16 = 1 << 3;
const VERSION: u16 = 20;
const VERSION_ZIP64: u16 = 45;

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub modified: DosTime,
    pub is_folder: bool,
}

impl Entry {
    fn flags(&self) -> u16 {
        if self.is_folder {
            UTF8
        } else {
            UTF8 | DESCRIPTOR
        }
    }

    fn zip64_size(&self) -> bool {
        self.size >= LIMIT_32
    }

    fn descriptor_len(&self) -> usize {
        if self.is_folder {
            0
        } else if self.zip64_size() {
            24
        } else {
            16
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DosTime {
    pub date: u16,
    pub time: u16,
}

impl DosTime {
    pub fn new(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> Self {
        if year < 1980 {
            return Self {
                date: 0x0021,
                time: 0,
            };
        }
        if year > 2107 {
            return Self {
                date: 0xff9f,
                time: 0xbf7d,
            };
        }

        let month = month.clamp(1, 12);
        let leap =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let days = [
            31,
            28 + u8::from(leap),
            31,
            30,
            31,
            30,
            31,
            31,
            30,
            31,
            30,
            31,
        ];
        let day = day.clamp(1, days[usize::from(month - 1)]);
        Self {
            date: ((year - 1980) << 9) | (u16::from(month) << 5) | u16::from(day),
            time: (u16::from(hour.min(23)) << 11)
                | (u16::from(minute.min(59)) << 5)
                | u16::from(second.min(58) / 2),
        }
    }
}

#[derive(Debug)]
pub struct Plan {
    entries: Vec<Entry>,
    offsets: Vec<u64>,
    directory_offset: u64,
    directory_len: u64,
    total_len: u64,
}

impl Plan {
    /// Panics if a cleaned name or the archive length cannot fit its ZIP field.
    pub fn new(mut entries: Vec<Entry>) -> Self {
        let mut names = BTreeSet::new();
        let mut next_suffix = BTreeMap::new();
        let mut offsets = Vec::with_capacity(entries.len());
        let mut directory_offset = 0_u64;
        let mut directory_len = 0_u64;

        for entry in &mut entries {
            entry.name = clean_name(&entry.name);
            if entry.is_folder {
                names.insert(entry.name.to_lowercase());
            }
        }

        for entry in &mut entries {
            if entry.is_folder {
                entry.name.push('/');
                entry.size = 0;
            } else {
                let key = entry.name.to_lowercase();
                if !names.insert(key.clone()) {
                    let suffix = next_suffix.entry(key).or_insert(2);
                    let (base, extension) = name_extension(&entry.name);
                    // Remember the next suffix so repeated names stay cheap.
                    loop {
                        let candidate = format!("{base} ({suffix}){extension}");
                        *suffix += 1;
                        if names.insert(candidate.to_lowercase()) {
                            entry.name = candidate;
                            break;
                        }
                    }
                }
            }
            assert!(
                u16::try_from(entry.name.len()).is_ok(),
                "ZIP entry name is too long"
            );

            offsets.push(directory_offset);
            directory_len = add_len(
                directory_len,
                (CENTRAL_LEN
                    + entry.name.len()
                    + extra_len(central_extra_fields(entry, directory_offset)))
                    as u64,
            );
            let local_len = LOCAL_LEN + entry.name.len() + extra_len(size_fields(entry));
            directory_offset = add_len(directory_offset, entry.size);
            directory_offset = add_len(
                directory_offset,
                (local_len + entry.descriptor_len()) as u64,
            );
        }

        let end_len = if zip64_end(entries.len(), directory_offset, directory_len) {
            END_LEN + ZIP64_END_LEN + LOCATOR_LEN
        } else {
            END_LEN
        };
        let total_len = add_len(add_len(directory_offset, directory_len), end_len as u64);
        Self {
            entries,
            offsets,
            directory_offset,
            directory_len,
            total_len,
        }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn total_len(&self) -> u64 {
        self.total_len
    }

    pub fn local_header(&self, index: usize) -> Vec<u8> {
        let entry = &self.entries[index];
        let fields = size_fields(entry);
        let extra = extra_len(fields);
        let mut bytes = Vec::with_capacity(LOCAL_LEN + entry.name.len() + extra);
        put32(&mut bytes, 0x0403_4b50);
        put16(&mut bytes, version(fields != 0));
        put_entry_fields(&mut bytes, entry, 0, extra);
        bytes.extend_from_slice(entry.name.as_bytes());
        put_extra(&mut bytes, entry, None, fields);
        bytes
    }

    pub fn descriptor(&self, index: usize, crc: u32) -> Vec<u8> {
        let entry = &self.entries[index];
        if entry.is_folder {
            return Vec::new();
        }

        let mut bytes = Vec::with_capacity(entry.descriptor_len());
        put32(&mut bytes, 0x0807_4b50);
        put32(&mut bytes, crc);
        if entry.zip64_size() {
            put64(&mut bytes, entry.size);
            put64(&mut bytes, entry.size);
        } else {
            put32(&mut bytes, entry.size as u32);
            put32(&mut bytes, entry.size as u32);
        }
        bytes
    }

    /// Supply one CRC per entry, in plan order. A folder's CRC is ignored.
    pub fn ending(&self, crcs: &[u32]) -> Vec<u8> {
        assert_eq!(
            crcs.len(),
            self.entries.len(),
            "ZIP needs one CRC per entry"
        );
        let mut bytes = Vec::with_capacity(
            usize::try_from(self.total_len - self.directory_offset)
                .expect("ZIP directory cannot fit in memory"),
        );
        for ((entry, &offset), &crc) in self.entries.iter().zip(&self.offsets).zip(crcs) {
            let fields = central_extra_fields(entry, offset);
            let version = version(fields != 0);
            let crc = if entry.is_folder { 0 } else { crc };
            put32(&mut bytes, 0x0201_4b50);
            put16(&mut bytes, version);
            put16(&mut bytes, version);
            put_entry_fields(&mut bytes, entry, crc, extra_len(fields));
            put16(&mut bytes, 0);
            put16(&mut bytes, 0);
            put16(&mut bytes, 0);
            put32(&mut bytes, if entry.is_folder { 0x10 } else { 0 });
            put32(&mut bytes, field32(offset));
            bytes.extend_from_slice(entry.name.as_bytes());
            put_extra(&mut bytes, entry, Some(offset), fields);
        }

        let count = self.entries.len();
        if zip64_end(count, self.directory_offset, self.directory_len) {
            put32(&mut bytes, 0x0606_4b50);
            put64(&mut bytes, (ZIP64_END_LEN - 12) as u64);
            put16(&mut bytes, VERSION_ZIP64);
            put16(&mut bytes, VERSION_ZIP64);
            put32(&mut bytes, 0);
            put32(&mut bytes, 0);
            put64(&mut bytes, count as u64);
            put64(&mut bytes, count as u64);
            put64(&mut bytes, self.directory_len);
            put64(&mut bytes, self.directory_offset);

            put32(&mut bytes, 0x0706_4b50);
            put32(&mut bytes, 0);
            put64(&mut bytes, self.directory_offset + self.directory_len);
            put32(&mut bytes, 1);
        }

        let count = count.min(usize::from(u16::MAX)) as u16;
        put32(&mut bytes, 0x0605_4b50);
        put16(&mut bytes, 0);
        put16(&mut bytes, 0);
        put16(&mut bytes, count);
        put16(&mut bytes, count);
        put32(&mut bytes, field32(self.directory_len));
        put32(&mut bytes, field32(self.directory_offset));
        put16(&mut bytes, 0);
        bytes
    }
}

fn clean_name(name: &str) -> String {
    let mut clean = String::with_capacity(name.len());
    for part in name
        .split(['/', '\\'])
        .filter(|part| !matches!(*part, "" | "." | ".."))
    {
        if !clean.is_empty() {
            clean.push('/');
        }
        clean.extend(part.chars().map(|ch| {
            if ch == ':' || ch.is_control() {
                '_'
            } else {
                ch
            }
        }));
    }
    if clean.is_empty() {
        clean.push_str("file");
    }
    clean
}

fn name_extension(name: &str) -> (&str, &str) {
    let leaf_start = name.rfind('/').map_or(0, |slash| slash + 1);
    match name[leaf_start..].rfind('.') {
        Some(dot) if dot != 0 => name.split_at(leaf_start + dot),
        _ => (name, ""),
    }
}

fn add_len(left: u64, right: u64) -> u64 {
    left.checked_add(right).expect("ZIP length exceeds u64")
}

fn version(zip64: bool) -> u16 {
    if zip64 { VERSION_ZIP64 } else { VERSION }
}

fn size_fields(entry: &Entry) -> usize {
    if entry.zip64_size() { 2 } else { 0 }
}

fn central_extra_fields(entry: &Entry, offset: u64) -> usize {
    size_fields(entry) + usize::from(offset >= LIMIT_32)
}

fn extra_len(fields: usize) -> usize {
    if fields == 0 { 0 } else { 4 + fields * 8 }
}

fn zip64_end(count: usize, offset: u64, len: u64) -> bool {
    count >= usize::from(u16::MAX) || offset >= LIMIT_32 || len >= LIMIT_32
}

fn field32(value: u64) -> u32 {
    value.min(LIMIT_32) as u32
}

fn put_entry_fields(bytes: &mut Vec<u8>, entry: &Entry, crc: u32, extra_len: usize) {
    put16(bytes, entry.flags());
    put16(bytes, 0);
    put16(bytes, entry.modified.time);
    put16(bytes, entry.modified.date);
    put32(bytes, crc);
    put32(bytes, field32(entry.size));
    put32(bytes, field32(entry.size));
    put16(bytes, entry.name.len() as u16);
    put16(bytes, extra_len as u16);
}

fn put_extra(bytes: &mut Vec<u8>, entry: &Entry, offset: Option<u64>, fields: usize) {
    if fields == 0 {
        return;
    }
    put16(bytes, 1);
    put16(bytes, (fields * 8) as u16);
    // Readers use the sentinel fields to know which values are present.
    if entry.zip64_size() {
        put64(bytes, entry.size);
        put64(bytes, entry.size);
    }
    if let Some(offset) = offset.filter(|&offset| offset >= LIMIT_32) {
        put64(bytes, offset);
    }
}

fn put16(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn put32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn put64(bytes: &mut Vec<u8>, value: u64) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

static CRC_TABLE: [[u32; 256]; 8] = crc_table();

const fn crc_table() -> [[u32; 256]; 8] {
    let mut table = [[0; 256]; 8];
    let mut byte = 0;
    while byte < 256 {
        let mut crc = byte as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = (crc >> 1) ^ if crc & 1 == 1 { 0xedb8_8320 } else { 0 };
            bit += 1;
        }
        table[0][byte] = crc;
        byte += 1;
    }

    let mut slice = 1;
    while slice < 8 {
        let mut byte = 0;
        while byte < 256 {
            let crc = table[slice - 1][byte];
            table[slice][byte] = (crc >> 8) ^ table[0][(crc & 0xff) as usize];
            byte += 1;
        }
        slice += 1;
    }
    table
}

pub struct Crc32(u32);

impl Crc32 {
    pub fn new() -> Self {
        Self(u32::MAX)
    }

    pub fn update(&mut self, bytes: &[u8]) {
        let mut crc = self.0;
        let (chunks, remainder) = bytes.as_chunks::<8>();
        for chunk in chunks {
            let word = crc ^ u32::from_le_bytes(chunk[..4].try_into().unwrap());
            crc = CRC_TABLE[7][(word & 0xff) as usize]
                ^ CRC_TABLE[6][((word >> 8) & 0xff) as usize]
                ^ CRC_TABLE[5][((word >> 16) & 0xff) as usize]
                ^ CRC_TABLE[4][(word >> 24) as usize]
                ^ CRC_TABLE[3][usize::from(chunk[4])]
                ^ CRC_TABLE[2][usize::from(chunk[5])]
                ^ CRC_TABLE[1][usize::from(chunk[6])]
                ^ CRC_TABLE[0][usize::from(chunk[7])];
        }
        for &byte in remainder {
            crc = (crc >> 8) ^ CRC_TABLE[0][usize::from(crc as u8 ^ byte)];
        }
        self.0 = crc;
    }

    pub fn finish(&self) -> u32 {
        !self.0
    }
}

impl Default for Crc32 {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{Crc32, DosTime, Entry, Plan};

    fn entry(name: &str, size: u64, is_folder: bool) -> Entry {
        Entry {
            name: name.into(),
            size,
            modified: DosTime::new(1980, 1, 1, 0, 0, 0),
            is_folder,
        }
    }

    fn crc(bytes: &[u8]) -> u32 {
        let mut crc = Crc32::new();
        crc.update(bytes);
        crc.finish()
    }

    #[test]
    fn crc_matches_known_values_and_chunk_boundaries() {
        let input = b"123456789";
        assert_eq!(crc(b""), 0);
        assert_eq!(crc(input), 0xcbf4_3926);
        for split in 0..=input.len() {
            let mut state = Crc32::new();
            state.update(&input[..split]);
            state.update(&input[split..]);
            assert_eq!(state.finish(), 0xcbf4_3926);
        }

        let input: Vec<u8> = (0..=255).cycle().take(4097).collect();
        for chunk_size in [1, 3, 7, 8, 9, 16, 23, 128] {
            let mut state = Crc32::new();
            for chunk in input.chunks(chunk_size) {
                state.update(chunk);
            }
            assert_eq!(state.finish(), crc(&input));
        }
    }

    #[test]
    fn dos_time_clamps_and_rounds_down() {
        let min = DosTime::new(1979, 12, 31, 23, 59, 59);
        assert_eq!((min.date, min.time), (0x0021, 0));
        let max = DosTime::new(2108, 1, 1, 0, 0, 0);
        assert_eq!((max.date, max.time), (0xff9f, 0xbf7d));
        let leap = DosTime::new(2000, 2, 30, 25, 70, 59);
        assert_eq!((leap.date, leap.time), (0x285d, 0xbf7d));
        let normal = DosTime::new(2100, 2, 30, 0, 0, 3);
        assert_eq!((normal.date, normal.time), (0xf05c, 1));
    }

    fn word(bytes: &[u8], offset: usize) -> u16 {
        u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
    }

    fn dword(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }

    fn qword(bytes: &[u8], offset: usize) -> u64 {
        u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
    }

    #[test]
    fn small_archive_matches_exact_bytes_and_parses() {
        let plan = Plan::new(vec![entry("a", 1, false), entry("\u{e9}", 99, true)]);
        let crcs = [crc(b"x"), u32::MAX];
        let mut archive = plan.local_header(0);
        archive.extend_from_slice(b"x");
        archive.extend(plan.descriptor(0, crcs[0]));
        archive.extend(plan.local_header(1));
        assert!(plan.descriptor(1, crcs[1]).is_empty());
        archive.extend(plan.ending(&crcs));
        let expected = [
            "504b030414000808000000002100000000000100000001000000010000006178",
            "504b07088316dc8c0100000001000000",
            "504b03041400000800000000210000000000000000000000000003000000c3a92f",
            "504b01021400140008080000000021008316dc8c010000000100000001000000000000000000000000000000000061",
            "504b0102140014000008000000002100000000000000000000000000030000000000000000001000000030000000c3a92f",
            "504b0506000000000200020060000000510000000000",
        ]
        .concat();
        assert_eq!(
            archive
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
            expected
        );
        assert_eq!(plan.total_len(), archive.len() as u64);

        let end = archive.len() - 22;
        assert_eq!(dword(&archive, end), 0x0605_4b50);
        assert_eq!(word(&archive, end + 10), 2);
        let mut central = dword(&archive, end + 16) as usize;
        assert_eq!(central + dword(&archive, end + 12) as usize, end);
        for (name, size, flags, expected_crc, attrs) in [
            ("a", 1, 0x0808, crcs[0], 0),
            ("\u{e9}/", 0, 0x0800, 0, 0x10),
        ] {
            assert_eq!(dword(&archive, central), 0x0201_4b50);
            assert_eq!(word(&archive, central + 8), flags);
            assert_eq!(word(&archive, central + 10), 0);
            assert_eq!(dword(&archive, central + 16), expected_crc);
            assert_eq!(dword(&archive, central + 20), size);
            assert_eq!(dword(&archive, central + 24), size);
            assert_eq!(dword(&archive, central + 38), attrs);
            let name_len = usize::from(word(&archive, central + 28));
            assert_eq!(
                &archive[central + 46..central + 46 + name_len],
                name.as_bytes()
            );

            let local = dword(&archive, central + 42) as usize;
            assert_eq!(dword(&archive, local), 0x0403_4b50);
            assert_eq!(word(&archive, local + 6), flags);
            assert_eq!(dword(&archive, local + 14), 0);
            assert_eq!(dword(&archive, local + 18), size);
            assert_eq!(dword(&archive, local + 22), size);
            assert_eq!(usize::from(word(&archive, local + 26)), name_len);
            assert_eq!(&archive[local + 30..local + 30 + name_len], name.as_bytes());
            central += 46 + name_len;
        }
        assert_eq!(central, end);
    }

    #[test]
    fn zip64_size_and_offset_use_only_required_extra_fields() {
        for size in [u64::from(u32::MAX), 5 << 30] {
            let single = Plan::new(vec![entry("a", size, false)]);
            let local = single.local_header(0);
            assert_eq!(word(&local, 4), 45);
            assert_eq!(dword(&local, 18), u32::MAX);
            assert_eq!(dword(&local, 22), u32::MAX);
            assert_eq!(word(&local, 28), 20);
            assert_eq!(dword(&local, 31), 0x0010_0001);
            assert_eq!(qword(&local, 35), size);
            assert_eq!(qword(&local, 43), size);

            let descriptor = single.descriptor(0, 42);
            assert_eq!(descriptor.len(), 24);
            assert_eq!(dword(&descriptor, 0), 0x0807_4b50);
            assert_eq!(dword(&descriptor, 4), 42);
            assert_eq!(qword(&descriptor, 8), size);
            assert_eq!(qword(&descriptor, 16), size);

            let end = single.ending(&[42]);
            assert_eq!(word(&end, 6), 45);
            assert_eq!(word(&end, 30), 20);
            assert_eq!(dword(&end, 20), u32::MAX);
            assert_eq!(dword(&end, 24), u32::MAX);
            assert_eq!(dword(&end, 42), 0);
            assert_eq!(dword(&end, 47), 0x0010_0001);
            assert_eq!(qword(&end, 51), size);
            assert_eq!(qword(&end, 59), size);
            check_zip64_end(&single, &end, 67, size + 75, 1);
        }

        let first_size = (3 << 30) - 47;
        let second_size = 2 << 30;
        let plan = Plan::new(vec![
            entry("a", first_size, false),
            entry("b", second_size, false),
            entry("c", 1, false),
        ]);
        let end = plan.ending(&[0, 0, 0]);
        let last = 94;
        let last_offset = (5 << 30) + 47;
        assert_eq!(word(&plan.local_header(2), 4), 20);
        assert_eq!(plan.descriptor(2, 0).len(), 16);
        assert_eq!(word(&end, last + 6), 45);
        assert_eq!(word(&end, last + 30), 12);
        assert_eq!(dword(&end, last + 20), 1);
        assert_eq!(dword(&end, last + 24), 1);
        assert_eq!(dword(&end, last + 42), u32::MAX);
        assert_eq!(dword(&end, last + 47), 0x0008_0001);
        assert_eq!(qword(&end, last + 51), last_offset);
        check_zip64_end(&plan, &end, 153, last_offset + 48, 3);
    }

    fn check_zip64_end(plan: &Plan, end: &[u8], directory: usize, offset: u64, count: u64) {
        assert_eq!(end.len(), directory + 98);
        assert_eq!(plan.total_len(), offset + end.len() as u64);
        assert_eq!(dword(end, directory), 0x0606_4b50);
        assert_eq!(qword(end, directory + 4), 44);
        assert_eq!(qword(end, directory + 24), count);
        assert_eq!(qword(end, directory + 32), count);
        assert_eq!(qword(end, directory + 40), directory as u64);
        assert_eq!(qword(end, directory + 48), offset);
        assert_eq!(dword(end, directory + 56), 0x0706_4b50);
        assert_eq!(qword(end, directory + 64), offset + directory as u64);
        assert_eq!(dword(end, directory + 72), 1);
        assert_eq!(dword(end, directory + 76), 0x0605_4b50);
        assert_eq!(
            word(end, directory + 86),
            count.min(u64::from(u16::MAX)) as u16
        );
        assert_eq!(
            dword(end, directory + 92),
            offset.min(u64::from(u32::MAX)) as u32
        );
    }

    #[test]
    fn zip64_count_threshold() {
        for count in [65_534, 65_535, 70_000] {
            let entries = (0..count)
                .map(|index| entry(&format!("{index:05}"), 0, false))
                .collect();
            let plan = Plan::new(entries);
            let end = plan.ending(&vec![0; count]);
            let directory = count * 51;
            let offset = directory as u64;
            if count == 65_534 {
                assert_eq!(end.len(), directory + 22);
                assert_eq!(word(&end, directory + 10), 65_534);
                assert_eq!(plan.total_len(), offset + end.len() as u64);
            } else {
                check_zip64_end(&plan, &end, directory, offset, count as u64);
            }
        }
    }

    #[test]
    fn cleans_names_and_deduplicates_files_ignoring_case() {
        let inputs = [
            ("..\\..\\x", false),
            ("/abs", false),
            ("C:\\x", false),
            ("a//b", false),
            ("/./../", false),
            ("c:\u{7f}\u{85}/", false),
            ("nested/folder", true),
            ("nested/folder/", false),
            ("X", false),
            ("a/report (2).txt", false),
            ("a/report.TXT", false),
            ("A/Report.txt", false),
            ("a/REPORT.txt", false),
            ("\u{c9}.txt", false),
            ("\u{e9}.txt", false),
        ];
        let plan = Plan::new(inputs.map(|(name, folder)| entry(name, 0, folder)).into());
        let names: Vec<_> = plan
            .entries()
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "x",
                "abs",
                "C_/x",
                "a/b",
                "file",
                "c___",
                "nested/folder/",
                "nested/folder (2)",
                "X (2)",
                "a/report (2).txt",
                "a/report.TXT",
                "A/Report (3).txt",
                "a/REPORT (4).txt",
                "\u{c9}.txt",
                "\u{e9} (2).txt",
            ]
        );
    }

    #[test]
    fn duplicate_file_suffix_avoids_a_later_folder() {
        let plan = Plan::new(vec![
            entry("a.txt", 0, false),
            entry("a.txt", 0, false),
            entry("A (2).txt", 0, true),
        ]);
        let names: Vec<_> = plan
            .entries()
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, ["a.txt", "a (3).txt", "A (2).txt/"]);
    }

    #[test]
    fn many_equal_names_are_numbered_without_restarting_the_search() {
        let plan = Plan::new(vec![entry("x.txt", 0, false); 20_000]);
        assert_eq!(plan.entries()[0].name, "x.txt");
        assert_eq!(plan.entries()[1].name, "x (2).txt");
        assert_eq!(plan.entries()[19_999].name, "x (20000).txt");
    }
}
