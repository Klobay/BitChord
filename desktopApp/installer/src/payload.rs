//! The app, carried inside the installer's own file.
//!
//! `setup.exe` is this program with three things after its last byte: the app's files as one zstd
//! stream, a few words about them, and a tail that says where both begin. Reading the tail is all
//! the first screen needs, so the window is up at once however large the app is.
//!
//! The tail is looked for from the end backwards rather than expected at it, because a code
//! signature, should the project ever have one, is added after everything else.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

const MAGIC: &[u8; 8] = b"BCSETUP2";
const TAIL: usize = 28;
const SIGNATURE_ROOM: u64 = 64 * 1024;

const END: u8 = 0;
const FILE: u8 = 1;
const FOLDER: u8 = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct Payload {
    pub version: String,
    /// Bytes on disk once unpacked.
    pub size: u64,
    /// Where the program itself ends, which is also all the uninstaller needs of it.
    pub start: u64,
    length: u64,
}

fn bad(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// A path inside the app folder, or an error for one that would lead anywhere else.
pub fn safe_relative(name: &str) -> io::Result<PathBuf> {
    let ok = !name.is_empty()
        && name.split('/').all(|part| {
            !part.is_empty() && part != "." && part != ".." && !part.contains(['\\', ':', '\0'])
        });
    if ok {
        Ok(name.split('/').collect())
    } else {
        Err(bad("unsafe path in the installer"))
    }
}

/// Finds the app inside `exe`. None for the bare program, which is what the uninstaller is.
pub fn find(exe: &mut File) -> io::Result<Option<Payload>> {
    let end = exe.seek(SeekFrom::End(0))?;
    let from = end.saturating_sub(SIGNATURE_ROOM);
    exe.seek(SeekFrom::Start(from))?;
    let mut last = Vec::new();
    exe.read_to_end(&mut last)?;
    let Some(at) = last.windows(TAIL).rposition(|w| &w[..8] == MAGIC) else { return Ok(None) };
    let word = |i: usize| u64::from_le_bytes(last[at + i..at + i + 8].try_into().unwrap());
    let (start, length) = (word(8), word(16));
    let about = u32::from_le_bytes(last[at + 24..at + 28].try_into().unwrap()) as u64;
    // Every part must sit exactly where the tail says, or this is not a tail but the constant above.
    if start.checked_add(length).and_then(|v| v.checked_add(about)) != Some(from + at as u64) || about < 8 {
        return Ok(None);
    }
    exe.seek(SeekFrom::Start(start + length))?;
    let mut words = vec![0; about as usize];
    exe.read_exact(&mut words)?;
    Ok(Some(Payload {
        size: u64::from_le_bytes(words[..8].try_into().unwrap()),
        version: String::from_utf8(words[8..].to_vec()).map_err(|_| bad("unreadable version"))?,
        start,
        length,
    }))
}

/// Says plainly that the data is bad. What the decoder has to say about it is not for a reader, and
/// comes as an error of no particular kind.
struct Checked<R>(R);

impl<R: Read> Read for Checked<R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        self.0.read(into).map_err(|e| match e.raw_os_error() {
            None if e.kind() == io::ErrorKind::Other => bad("damaged installer"),
            _ => e,
        })
    }
}

/// Unpacks into `into`, which exists and is empty, and returns what was made there: `/`-separated,
/// with one more at the end for a folder.
/// `on_bytes` hears the running total and stops the work by returning false.
pub fn unpack(
    exe: &mut File,
    payload: &Payload,
    into: &Path,
    on_bytes: &mut dyn FnMut(u64) -> bool,
) -> io::Result<Vec<String>> {
    exe.seek(SeekFrom::Start(payload.start))?;
    let mut stream = zstd::Decoder::new(exe.take(payload.length))?;
    stream.window_log_max(27)?;
    let mut stream = Checked(stream);
    let mut files = Vec::new();
    let mut done = 0u64;
    let mut buffer = vec![0u8; 1 << 18];
    loop {
        let mut kind = [0u8];
        stream.read_exact(&mut kind)?;
        if kind[0] == END {
            break;
        }
        let mut two = [0u8; 2];
        stream.read_exact(&mut two)?;
        let mut name = vec![0; u16::from_le_bytes(two) as usize];
        stream.read_exact(&mut name)?;
        let name = String::from_utf8(name).map_err(|_| bad("unreadable file name"))?;
        let path = into.join(safe_relative(&name)?);
        if kind[0] == FOLDER {
            fs::create_dir_all(&path)?;
            files.push(name + "/");
            continue;
        }
        if kind[0] != FILE {
            return Err(bad("damaged installer"));
        }
        let mut eight = [0u8; 8];
        stream.read_exact(&mut eight)?;
        let mut left = u64::from_le_bytes(eight);
        stream.read_exact(&mut eight)?;
        let changed = UNIX_EPOCH + Duration::from_secs(u64::from_le_bytes(eight));
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = File::create(&path)?;
        while left > 0 {
            let want = buffer.len().min(left as usize);
            stream.read_exact(&mut buffer[..want])?;
            out.write_all(&buffer[..want])?;
            left -= want as u64;
            done += want as u64;
            if !on_bytes(done) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
            }
        }
        // Java takes the archive of the app's classes for stale unless the jars are as old as they
        // were when it was made.
        out.set_modified(changed)?;
        files.push(name);
    }
    // Reads the frame's checksum, so a damaged download is caught before anything is replaced.
    if stream.read(&mut [0u8])? != 0 || done != payload.size {
        return Err(bad("damaged installer"));
    }
    Ok(files)
}

fn walk(root: &Path, at: &Path, out: &mut Vec<(String, PathBuf, bool)>) -> io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(at)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let name = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        safe_relative(&name)?;
        let folder = entry.file_type()?.is_dir();
        out.push((name, path.clone(), folder));
        if folder {
            walk(root, &path, out)?;
        }
    }
    Ok(())
}

/// Writes `program` with the folder `app` inside it to `setup`.
pub fn pack(program: &Path, app: &Path, version: &str, setup: &Path, level: i32) -> io::Result<Payload> {
    let mut out = File::create(setup)?;
    let start = io::copy(&mut File::open(program)?, &mut out)?;
    let mut entries = Vec::new();
    walk(app, app, &mut entries)?;
    let mut size = 0u64;
    let mut stream = zstd::Encoder::new(&mut out, level)?;
    stream.include_checksum(true)?;
    stream.long_distance_matching(true)?;
    stream.window_log(27)?;
    stream.multithread(std::thread::available_parallelism().map_or(1, |n| n.get() as u32))?;
    for (name, path, folder) in &entries {
        stream.write_all(&[if *folder { FOLDER } else { FILE }])?;
        stream.write_all(&(name.len() as u16).to_le_bytes())?;
        stream.write_all(name.as_bytes())?;
        if !*folder {
            let mut file = File::open(path)?;
            let about = file.metadata()?;
            let length = about.len();
            let changed = about.modified()?.duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
            stream.write_all(&length.to_le_bytes())?;
            stream.write_all(&changed.to_le_bytes())?;
            if io::copy(&mut file, &mut stream)? != length {
                return Err(bad("a file changed while it was being packed"));
            }
            size += length;
        }
    }
    stream.write_all(&[END])?;
    stream.finish()?;
    let length = out.stream_position()? - start;
    out.write_all(&size.to_le_bytes())?;
    out.write_all(version.as_bytes())?;
    out.write_all(MAGIC)?;
    out.write_all(&start.to_le_bytes())?;
    out.write_all(&length.to_le_bytes())?;
    out.write_all(&(8 + version.len() as u32).to_le_bytes())?;
    Ok(Payload { version: version.into(), size, start, length })
}
