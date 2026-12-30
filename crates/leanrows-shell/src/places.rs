//! The remembered places: where the reader stopped in each file (ADR 0008).
//!
//! One small text file per user holds a line for each file: hashes that
//! recognise the file, and numbers for the place. It holds no name, path or
//! text. The Android app keeps the same lines by the same rules, so the
//! examples in the tests here are its examples too.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

/// The most files the store remembers; the oldest line is dropped first.
pub const MAX_PLACES: usize = 1_000;

/// The most bytes read from the store. A full store is about half of it.
pub const MAX_PLACES_FILE_BYTES: usize = 256 * 1_024;

/// How much of the start of a text file its content hash covers.
pub const HEAD_BYTES: usize = 16 * 1_024;

/// Rows and columns past this are not places. A row is a byte at least, so
/// this is more than any file holds.
const MAX_POSITION: u64 = 1 << 62;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// FNV-1a, 64 bits, as `LeanBook` keys its books. The Android app computes
/// the same values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Hash(u64);

impl Default for Hash {
    fn default() -> Self {
        Self(FNV_OFFSET)
    }
}

impl Hash {
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self::default().with(bytes)
    }

    #[must_use]
    pub fn with(mut self, bytes: &[u8]) -> Self {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(FNV_PRIME);
        }
        self
    }

    /// Adds a number as its eight little-endian bytes.
    #[must_use]
    pub fn with_number(self, number: u64) -> Self {
        self.with(&number.to_le_bytes())
    }

    #[must_use]
    pub const fn value(self) -> u64 {
        self.0
    }
}

/// What recognises an open file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileKey {
    content: ContentKey,
    /// The hash of the file's full path; 0 where there is none (Android).
    path: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum ContentKey {
    /// The first bytes of a text file, at most [`HEAD_BYTES`]. They are kept
    /// because a line may have been saved when the file was shorter.
    Head(Box<[u8]>),
    /// What a workbook's ZIP directory says of its parts.
    Workbook(u64),
}

impl FileKey {
    /// A text file by its first bytes. Bytes past [`HEAD_BYTES`] are not
    /// used, so a file that grows keeps its key.
    #[must_use]
    pub fn text(first_bytes: &[u8], path: u64) -> Self {
        let head = &first_bytes[..first_bytes.len().min(HEAD_BYTES)];
        Self {
            content: ContentKey::Head(head.into()),
            path,
        }
    }

    /// A workbook by the hash of its ZIP directory.
    #[must_use]
    pub const fn workbook(directory: u64, path: u64) -> Self {
        Self {
            content: ContentKey::Workbook(directory),
            path,
        }
    }

    /// The hash and the length a line saved now holds.
    fn saved_content(&self) -> (u64, usize) {
        match &self.content {
            ContentKey::Head(head) => (Hash::of(head).value(), head.len()),
            ContentKey::Workbook(directory) => (*directory, 0),
        }
    }

    /// The hash of the file's content for each of `lengths`, shortest first.
    /// One pass over the first bytes gives them all.
    fn contents(&self, lengths: impl Iterator<Item = usize>) -> Vec<(usize, u64)> {
        let head = match &self.content {
            ContentKey::Head(head) => head,
            ContentKey::Workbook(directory) => return vec![(0, *directory)],
        };
        let mut lengths: Vec<usize> = lengths
            .filter(|length| (1..=head.len()).contains(length))
            .collect();
        lengths.sort_unstable();
        lengths.dedup();
        let mut hash = Hash::default();
        let mut start = 0;
        lengths
            .into_iter()
            .map(|length| {
                hash = hash.with(&head[start..length]);
                start = length;
                (length, hash.value())
            })
            .collect()
    }
}

/// Where the reader stopped, in the file's own order.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Place {
    /// The shown sheet's workbook index plus 1; 0 for text files.
    pub sheet: u64,
    /// The top row, counted from 0.
    pub row: u64,
    /// The first data column in view, counted from 0.
    pub column: u64,
    /// A row at or above `row`, the byte it starts at, and the evidence that
    /// the file still has it there. All 0 without one.
    pub anchor_row: u64,
    pub anchor_offset: u64,
    pub evidence: u64,
}

impl Place {
    /// Whether this is where a file opens anyway: the first row and column
    /// of a text file. In a workbook the sheet is a place even at its top.
    #[must_use]
    pub const fn is_start(&self) -> bool {
        self.sheet == 0 && self.row == 0 && self.column == 0
    }

    const fn is_valid(&self) -> bool {
        self.row < MAX_POSITION
            && self.column < MAX_POSITION
            && self.sheet < MAX_POSITION
            && self.anchor_row <= self.row
            && self.anchor_offset < MAX_POSITION
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Line {
    content: u64,
    length: usize,
    path: u64,
    place: Place,
}

impl Line {
    /// What a line is recognised by: content, length and path.
    fn recognised_by(text: &str) -> Option<(u64, usize, u64)> {
        let mut parts = text.split(' ').skip(1);
        let content = hash(parts.next()?)?;
        let length = usize::try_from(number(parts.next()?)?).ok()?;
        Some((content, length, hash(parts.next()?)?))
    }

    /// `v1 <content> <length> <path> <sheet> <row> <column> <anchor row>
    /// <anchor offset> <evidence>`: hashes in 16 hexadecimal digits, the
    /// rest in decimal, one space between.
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split(' ');
        if parts.next()? != "v1" {
            return None;
        }
        let line = Self {
            content: hash(parts.next()?)?,
            length: usize::try_from(number(parts.next()?)?).ok()?,
            path: hash(parts.next()?)?,
            place: Place {
                sheet: number(parts.next()?)?,
                row: number(parts.next()?)?,
                column: number(parts.next()?)?,
                anchor_row: number(parts.next()?)?,
                anchor_offset: number(parts.next()?)?,
                evidence: hash(parts.next()?)?,
            },
        };
        (parts.next().is_none() && line.length <= HEAD_BYTES && line.place.is_valid())
            .then_some(line)
    }

    fn write(&self, out: &mut String) {
        use std::fmt::Write as _;
        let place = &self.place;
        let _ = writeln!(
            out,
            "v1 {:016x} {} {:016x} {} {} {} {} {} {:016x}",
            self.content,
            self.length,
            self.path,
            place.sheet,
            place.row,
            place.column,
            place.anchor_row,
            place.anchor_offset,
            place.evidence
        );
    }
}

fn hash(text: &str) -> Option<u64> {
    let digits = text.len() == 16 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    digits.then(|| u64::from_str_radix(text, 16).ok()).flatten()
}

fn number(text: &str) -> Option<u64> {
    let digits = (1..=20).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}

/// The lines of the store, oldest first.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Places {
    lines: Vec<Line>,
}

impl Places {
    /// Reads the store's text. A line that breaks the rules is dropped, and
    /// only the newest [`MAX_PLACES`] are kept.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut lines: Vec<Line> = text.lines().filter_map(Line::parse).collect();
        drop_oldest(&mut lines);
        Self { lines }
    }

    /// [`Self::parse`] for one file: only the lines that may be its own are
    /// read whole, so opening does not wait for the other places.
    #[must_use]
    pub fn parse_for(text: &str, file: &FileKey) -> Self {
        let lines: Vec<_> = text
            .lines()
            .filter_map(|line| Line::recognised_by(line).map(|parts| (line, parts)))
            .collect();
        let contents = file.contents(lines.iter().map(|(_, (_, length, _))| *length));
        let lines = lines
            .into_iter()
            .filter(|(_, (content, length, path))| {
                *path == file.path || contents.binary_search(&(*length, *content)).is_ok()
            })
            .filter_map(|(line, _)| Line::parse(line))
            .collect();
        Self { lines }
    }

    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for line in &self.lines {
            line.write(&mut out);
        }
        out
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The place saved for a file. The same content at the same path wins,
    /// then the same content anywhere (a copied or moved file, or one that
    /// grew), then the same path (an edited file). Among equals the longest
    /// content wins, then the newest line.
    #[must_use]
    pub fn get(&self, file: &FileKey) -> Option<Place> {
        let contents = file.contents(self.lines.iter().map(|line| line.length));
        self.lines
            .iter()
            .enumerate()
            .filter_map(|(index, line)| {
                // A text file starts with the bytes the line was saved for.
                let content = contents.binary_search(&(line.length, line.content)).is_ok();
                let path = file.path != 0 && file.path == line.path;
                let length = if content { line.length } else { 0 };
                (content || path).then_some(((content, path, length, index), line.place))
            })
            .max_by_key(|(rank, _)| *rank)
            .map(|(_, place)| place)
    }

    /// Saves a file's place as the newest line, in place of the line for the
    /// same path, or, without paths, for the same content. The start of a
    /// file is saved only over a place it had: a file read from its start
    /// leaves no line. Returns whether anything changed.
    pub fn set(&mut self, file: &FileKey, place: Place) -> bool {
        if !place.is_valid() || (place.is_start() && self.get(file).is_none_or(|p| p.is_start())) {
            return false;
        }
        let (content, length) = file.saved_content();
        self.lines.retain(|line| {
            if file.path == 0 {
                line.path != 0 || line.content != content || line.length != length
            } else {
                line.path != file.path
            }
        });
        self.lines.push(Line {
            content,
            length,
            path: file.path,
            place,
        });
        drop_oldest(&mut self.lines);
        true
    }
}

fn drop_oldest(lines: &mut Vec<Line>) {
    let extra = lines.len().saturating_sub(MAX_PLACES);
    lines.drain(..extra);
}

/// The user's store: `%LOCALAPPDATA%\LeanRows\places.txt` on Windows,
/// `~/Library/Application Support/LeanRows/places.txt` on macOS and
/// `$XDG_STATE_HOME/leanrows/places.txt` (`~/.local/state` by default)
/// elsewhere. `None` when the system names no such folder: then nothing is
/// remembered.
#[must_use]
pub fn default_file() -> Option<PathBuf> {
    let folder = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let directory = if cfg!(windows) {
        folder("LOCALAPPDATA")?.join("LeanRows")
    } else if cfg!(target_os = "macos") {
        folder("HOME")?.join("Library/Application Support/LeanRows")
    } else {
        folder("XDG_STATE_HOME")
            .or_else(|| folder("HOME").map(|home| home.join(".local/state")))?
            .join("leanrows")
    };
    Some(directory.join("places.txt"))
}

/// The variable that names a folder for a test run's store.
pub const TEST_FOLDER_VARIABLE: &str = "LEANROWS_TEST_PLACES_DIR";

/// The store of a test run: in the folder [`TEST_FOLDER_VARIABLE`] names, or
/// none, so that no test reads or writes the reader's own places.
#[must_use]
pub fn test_file() -> Option<PathBuf> {
    std::env::var_os(TEST_FOLDER_VARIABLE).map(|folder| PathBuf::from(folder).join("places.txt"))
}

/// One process writes at a time from one thread. Two processes (a portable
/// and an installed copy) read the file again before each write, so each
/// keeps the other's lines unless both write at the same moment; then the
/// later one wins and one place is lost.
static WRITING: Mutex<()> = Mutex::new(());

/// Counts [`forget_all`], so a place noted before it is not saved after it.
static FORGOTTEN: AtomicU64 = AtomicU64::new(0);

/// The number of times this process forgot all places.
#[must_use]
pub fn times_forgotten() -> u64 {
    FORGOTTEN.load(Ordering::Acquire)
}

/// The store as it is now. A missing or damaged file has no places.
#[must_use]
pub fn load(file: &Path) -> Places {
    Places::parse(&read(file))
}

/// The place saved for `key` in the store.
#[must_use]
pub fn find(file: &Path, key: &FileKey) -> Option<Place> {
    Places::parse_for(&read(file), key).get(key)
}

fn read(file: &Path) -> String {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    let read = fs::File::open(file).and_then(|file| {
        file.take(u64::try_from(MAX_PLACES_FILE_BYTES).unwrap_or(u64::MAX))
            .read_to_end(&mut bytes)
    });
    match read {
        Ok(_) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => String::new(),
    }
}

/// Saves one file's place, unless the places were forgotten since `noted`
/// (a [`times_forgotten`]).
///
/// # Errors
/// Returns the I/O error when the store cannot be written; the old one stays.
pub fn save(file: &Path, key: &FileKey, place: Place, noted: u64) -> io::Result<()> {
    let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    if noted != times_forgotten() {
        return Ok(());
    }
    let mut places = load(file);
    if !places.set(key, place) {
        return Ok(());
    }
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    // Written whole to a new file that then replaces the old one.
    let next = file.with_extension(format!("{}.new", std::process::id()));
    fs::write(&next, places.to_text())
        .and_then(|()| fs::rename(&next, file))
        .inspect_err(|_| {
            let _ = fs::remove_file(&next);
        })
}

/// Forgets every remembered place.
///
/// # Errors
/// Returns the I/O error when the store cannot be removed.
pub fn forget_all(file: &Path) -> io::Result<()> {
    let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    FORGOTTEN.fetch_add(1, Ordering::AcqRel);
    match fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// A place as a window sees it: the row at the top, and the first column in
/// view after the row numbers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ViewPlace {
    pub row: u64,
    pub column: usize,
}

/// A window's side of reopening: the view moves to the remembered place
/// once, and not at all when the reader moved first.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ResumeGate {
    closed: bool,
}

impl ResumeGate {
    /// The reader scrolled, clicked, sorted, searched or went to a row.
    pub fn reader_moved(&mut self) {
        self.closed = true;
    }

    /// The place to show now, if an event carries one that was not shown.
    pub fn take(&mut self, resumed: Option<ViewPlace>) -> Option<ViewPlace> {
        let view = resumed.filter(|_| !self.closed);
        self.closed |= view.is_some();
        view
    }
}

#[cfg(test)]
mod tests {
    use super::{
        FileKey, HEAD_BYTES, Hash, MAX_PLACES, Place, Places, ResumeGate, ViewPlace, forget_all,
        load, save, times_forgotten,
    };

    fn at(row: u64) -> Place {
        Place {
            row,
            ..Place::default()
        }
    }

    #[test]
    fn hashes_and_lines_are_the_ones_the_android_app_writes() {
        assert_eq!(Hash::of(b"").value(), 0xcbf2_9ce4_8422_2325);
        assert_eq!(Hash::of(b"a").value(), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(Hash::of(b"foobar").value(), 0x8594_4171_f739_67e8);
        let mut places = Places::default();
        let place = Place {
            sheet: 2,
            row: 1_234_567,
            column: 9,
            anchor_row: 1_234_000,
            anchor_offset: 98_765_432,
            evidence: 0xab,
        };
        assert!(places.set(&FileKey::text(b"foobar", 0), place));
        let text = "v1 85944171f73967e8 6 0000000000000000 2 1234567 9 1234000 98765432 00000000000000ab\n";
        assert_eq!(places.to_text(), text);
        assert_eq!(Places::parse(text), places);
        assert_eq!(places.get(&FileKey::text(b"foobar", 0)), Some(place));
    }

    #[test]
    fn lines_that_break_the_rules_are_dropped_and_the_rest_stay() {
        let good = "v1 85944171f73967e8 6 0000000000000001 0 5 0 5 60 00000000000000ab";
        let bad = [
            "",
            "v2 85944171f73967e8 6 0000000000000001 0 5 0 5 60 00000000000000ab",
            "v1 85944171F73967E8 6 0000000000000001 0 5 0 5 60 00000000000000ab",
            "v1 85944171f73967e8 6 0000000000000001 0 5 0 6 60 00000000000000ab",
            "v1 85944171f73967e8 16385 0000000000000001 0 5 0 5 60 00000000000000ab",
            "v1 85944171f73967e8 6 0000000000000001 0 -5 0 5 60 00000000000000ab",
            "v1 85944171f73967e8 6 0000000000000001 0 +5 0 5 60 00000000000000ab",
            "v1 85944171f73967e8 6 0000000000000001 0 99999999999999999999 0 5 60 00000000000000ab",
            "v1 85944171f73967e8 6 0000000000000001 0 5 0 5 60",
            "v1 85944171f73967e8 6 0000000000000001 0 5 0 5 60 00000000000000ab x",
            "\u{fffd}\0",
        ];
        for line in bad {
            assert_eq!(Places::parse(line).len(), 0, "{line:?}");
            let places = Places::parse(&format!("{line}\n{good}\n{line}"));
            assert_eq!(places.to_text(), format!("{good}\n"), "{line:?}");
        }
    }

    #[test]
    fn a_file_that_grew_moved_or_was_edited_keeps_its_place() {
        let mut places = Places::default();
        places.set(&FileKey::text(b"id,name\n1,a\n", 7), at(3));
        let get = |bytes: &[u8], path| places.get(&FileKey::text(bytes, path)).map(|p| p.row);
        assert_eq!(get(b"id,name\n1,a\n2,b\n", 7), Some(3), "grew");
        assert_eq!(get(b"id,name\n1,a\n", 8), Some(3), "moved");
        assert_eq!(get(b"id,name\n9,z\n", 7), Some(3), "edited");
        assert_eq!(get(b"id,name\n9,z\n", 8), None, "another file");
        assert_eq!(get(b"id,name\n", 8), None, "the start of the file");
        // Without paths, as on Android, only the content counts.
        assert_eq!(get(b"id,name\n9,z\n", 0), None);
        let mut long = vec![b'x'; HEAD_BYTES];
        places.set(&FileKey::text(&long, 1), at(4));
        long.push(b'y');
        assert_eq!(places.get(&FileKey::text(&long, 2)).map(|p| p.row), Some(4));
    }

    #[test]
    fn the_same_content_at_the_same_path_wins_then_content_then_path() {
        let mut places = Places::default();
        places.set(&FileKey::text(b"aa", 1), at(1));
        places.set(&FileKey::text(b"aaaa", 2), at(2));
        places.set(&FileKey::text(b"bbbb", 3), at(3));
        let get = |bytes: &[u8], path| places.get(&FileKey::text(bytes, path)).map(|p| p.row);
        assert_eq!(get(b"aaaa", 1), Some(1));
        assert_eq!(get(b"aaaa", 9), Some(2));
        assert_eq!(get(b"aaaa", 3), Some(2));
        assert_eq!(get(b"cccc", 3), Some(3));
    }

    #[test]
    fn reading_the_store_for_one_file_finds_what_reading_all_of_it_finds() {
        let text = |bytes: &[u8], path| FileKey::text(bytes, path);
        let files = [
            text(b"a,b\r\n1,2\r\n", 1),
            text(b"a,b\r\n1,2\r\n3,4\r\n", 2),
            text(b"a,b\r\n1,2\r\n", 3),
            text(b"other", 1),
            text(b"other", 0),
            FileKey::workbook(7, 4),
            FileKey::workbook(7, 0),
            FileKey::workbook(8, 1),
        ];
        let mut places = Places::default();
        for (row, file) in (5_u64..).zip(&files[..6]) {
            assert!(places.set(file, at(row)));
        }
        let stored = format!("damaged\n{}v1 zz\n", places.to_text());
        let mut found = 0;
        for file in files.iter().chain([&text(b"none", 9), &text(b"", 0)]) {
            let one = Places::parse_for(&stored, file).get(file);
            assert_eq!(one, Places::parse(&stored).get(file), "{file:?}");
            found += usize::from(one.is_some());
        }
        assert_eq!(found, 8);
    }

    #[test]
    fn a_workbook_and_a_text_file_are_never_the_same_file() {
        let mut places = Places::default();
        let sheet = Place {
            sheet: 1,
            ..Place::default()
        };
        assert!(places.set(&FileKey::workbook(Hash::of(b"aa").value(), 0), sheet));
        assert_eq!(places.get(&FileKey::text(b"aa", 0)), None);
        assert_eq!(
            places.get(&FileKey::workbook(Hash::of(b"aa").value(), 5)),
            Some(sheet)
        );
        assert_eq!(places.get(&FileKey::workbook(1, 5)), None);
    }

    #[test]
    fn the_start_of_a_file_is_saved_only_over_a_place() {
        let mut places = Places::default();
        let file = FileKey::text(b"aa", 1);
        assert!(!places.set(&file, at(0)));
        assert!(places.is_empty());
        assert!(places.set(&file, at(9)));
        // From the place it was moved to, the old line must not come back.
        let moved = FileKey::text(b"aa", 2);
        assert!(places.set(&moved, at(0)));
        assert_eq!(places.get(&moved), Some(at(0)));
        assert_eq!(places.get(&file), Some(at(9)));
    }

    #[test]
    fn the_oldest_places_go_first_and_a_saved_file_is_the_newest() {
        let mut places = Places::default();
        for file in 1..=MAX_PLACES as u64 {
            places.set(&FileKey::text(&file.to_le_bytes(), file), at(file));
        }
        places.set(&FileKey::text(&1_u64.to_le_bytes(), 1), at(70));
        places.set(&FileKey::text(b"one more", 2_000), at(5));
        assert_eq!(places.len(), MAX_PLACES);
        let get = |file: u64| places.get(&FileKey::text(&file.to_le_bytes(), file));
        assert_eq!(get(1), Some(at(70)));
        assert_eq!(get(2), None);
        assert_eq!(get(3), Some(at(3)));
        assert!(places.to_text().len() < super::MAX_PLACES_FILE_BYTES);
        let too_many = format!("{}{}", places.to_text(), places.to_text());
        assert_eq!(Places::parse(&too_many), places);
    }

    #[test]
    fn the_store_survives_damage_and_forgetting_beats_an_older_note()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = std::env::temp_dir().join(format!("leanrows-places-{}", std::process::id()));
        let store = folder.join("deep").join("places.txt");
        let file = FileKey::text(b"aa", 1);
        assert_eq!(load(&store).len(), 0);
        save(&store, &file, at(4), times_forgotten())?;
        assert_eq!(load(&store).get(&file), Some(at(4)));
        std::fs::write(&store, b"\xff\x00not a place\n")?;
        assert_eq!(load(&store).len(), 0);
        let noted = times_forgotten();
        save(&store, &file, at(5), noted)?;
        assert_eq!(std::fs::read_dir(folder.join("deep"))?.count(), 1);
        forget_all(&store)?;
        assert!(!store.exists());
        save(&store, &file, at(6), noted)?;
        assert!(!store.exists());
        forget_all(&store)?;
        std::fs::remove_dir_all(folder)?;
        Ok(())
    }

    #[test]
    fn the_view_moves_once_and_never_after_the_reader_moved() {
        let view = ViewPlace { row: 9, column: 1 };
        let mut gate = ResumeGate::default();
        assert_eq!(gate.take(None), None);
        assert_eq!(gate.take(Some(view)), Some(view));
        assert_eq!(gate.take(Some(view)), None);
        let mut gate = ResumeGate::default();
        gate.reader_moved();
        assert_eq!(gate.take(Some(view)), None);
    }
}
