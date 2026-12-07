//! The stores' logs, written by one thread per process. A store encodes its records straight into what the thread takes
//! next, so its caller makes no syscall and no allocation of its own; the thread writes what was handed over together
//! in one write per log, in order, unsynced like a WAL commit under synchronous=NORMAL: a crash of the app loses at
//! most what was not written yet, a power cut the last writes. A store compacts its log by handing over the whole of
//! it, its live records shared with no copy: the thread writes them to a file beside it, synced, then renames it over
//! the log. A whole log takes the place of every append handed over before it. A write that failed is kept and tried
//! again with the next hand-over; the listeners hear the first failure, and again once every write is done. The thread
//! sleeps on a condition with no timer, wakes only for work, and the process's exit waits for it.

use std::fs::{File, OpenOptions};
use std::io::{self, IoSlice, Write};
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

#[derive(Debug)]
pub struct Log {
    slot: Arc<Slot>,
    /// The log's length after its last whole hand-over, or when it opened.
    compacted: u64,
    /// Bytes appended since.
    appended: u64,
}

#[derive(Debug)]
struct Slot {
    path: PathBuf,
    /// The writer's alone, but for the result of a sync.
    disk: Mutex<Disk>,
}

#[derive(Debug)]
struct Disk {
    /// Opened by the first write: until then the file may not exist.
    file: Option<File>,
    /// The bytes the file holds; past them, a record a crash or a failed write tore, cut off when it opens.
    len: u64,
    synced: Option<io::Result<()>>,
    #[cfg(test)]
    writes: usize,
}

/// One log's work: what was handed over since the writer last took it. Each part done is cleared, so a failed write
/// tries again only what is left.
#[derive(Debug)]
struct Work {
    slot: Arc<Slot>,
    /// Records a store shares, written before `bytes`.
    records: Vec<Arc<[u8]>>,
    bytes: Vec<u8>,
    /// `records` then `bytes` are the whole log.
    whole: bool,
    sync: bool,
}

#[derive(Debug)]
struct Queue {
    work: Vec<Work>,
    /// Work whose write failed, tried again before the next.
    failed: Vec<Work>,
    handed: u64,
    /// How many hand-overs the writer went through.
    written: u64,
    started: bool,
    /// Whether the writer sleeps on `WAKE`, and how many threads on `DONE`: only they get a wakeup.
    parked: bool,
    waiting: usize,
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue {
    work: Vec::new(),
    failed: Vec::new(),
    handed: 0,
    written: 0,
    started: false,
    parked: false,
    waiting: 0,
});
/// The next listener's id, and the listeners.
static LISTENERS: Mutex<(u64, Vec<(u64, Listener)>)> = Mutex::new((0, Vec::new()));
static WAKE: Condvar = Condvar::new();
static DONE: Condvar = Condvar::new();
/// The writer's wakeups that found nothing to do.
#[cfg(test)]
static IDLE_WAKEUPS: AtomicU64 = AtomicU64::new(0);

/// Hears that the logs are not saved, with the first error, then that they are again.
type Listener = Box<dyn Fn(Option<&io::Error>) + Send + Sync>;

/// Listens until dropped.
#[derive(Debug)]
pub struct Listening(u64);

/// Has `listener` hear, on the writer's thread, when the logs stop and start being saved.
pub fn listen(listener: impl Fn(Option<&io::Error>) + Send + Sync + 'static) -> Listening {
    let mut listeners = LISTENERS.lock().unwrap_or_else(PoisonError::into_inner);
    listeners.0 += 1;
    let id = listeners.0;
    listeners.1.push((id, Box::new(listener)));
    drop(listeners);
    Listening(id)
}

impl Drop for Listening {
    fn drop(&mut self) {
        LISTENERS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .retain(|(id, _)| *id != self.0);
    }
}

fn queue() -> MutexGuard<'static, Queue> {
    QUEUE.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Work {
    /// Takes in what was handed over after it.
    fn take(&mut self, newer: Self) {
        self.sync |= newer.sync;
        if newer.whole {
            self.records = newer.records;
            self.bytes = newer.bytes;
            self.whole = true;
            return;
        }
        for record in newer.records {
            self.share(record);
        }
        if self.bytes.is_empty() {
            self.bytes = newer.bytes;
        } else {
            self.bytes.extend_from_slice(&newer.bytes);
        }
    }

    fn share(&mut self, record: Arc<[u8]>) {
        // Bytes before a shared record keep their place: they join the records.
        if !self.bytes.is_empty() {
            let bytes = std::mem::take(&mut self.bytes);
            self.records.push(bytes.into());
        }
        self.records.push(record);
    }

    /// Writes it, and the error when that failed.
    fn write(&mut self) -> Option<io::Error> {
        let slot = Arc::clone(&self.slot);
        let mut disk = slot.disk.lock().unwrap_or_else(PoisonError::into_inner);
        let sync = self.sync;
        let result = disk.write(&slot, self);
        let error = result.as_ref().err().map(|error| {
            error.raw_os_error().map_or_else(
                || io::Error::new(error.kind(), error.to_string()),
                io::Error::from_raw_os_error,
            )
        });
        if sync {
            disk.synced = Some(result);
        }
        error
    }
}

impl Disk {
    fn write(&mut self, slot: &Slot, work: &mut Work) -> io::Result<()> {
        if work.whole {
            self.replace(&slot.path, &work.records, &work.bytes)?;
            work.whole = false;
            work.records = Vec::new();
            work.bytes = Vec::new();
        }
        if !work.records.is_empty() || !work.bytes.is_empty() {
            let file = self.open(&slot.path)?;
            if let Err(error) = write_all(file, &work.records, &work.bytes) {
                // Reopened by the next write, which cuts off what this one wrote.
                self.file = None;
                return Err(error);
            }
            self.len += whole_len(&work.records, &work.bytes);
            work.records = Vec::new();
            work.bytes = Vec::new();
            #[cfg(test)]
            {
                self.writes += 1;
            }
        }
        if work.sync {
            stitch_sdk::sync(self.open(&slot.path)?)?;
            // A whole log's rename too.
            stitch_sdk::sync(&File::open(
                slot.path.parent().unwrap_or_else(|| Path::new(".")),
            )?)?;
            work.sync = false;
        }
        Ok(())
    }

    /// The file, opened for appends, a torn tail cut off.
    fn open(&mut self, path: &Path) -> io::Result<&mut File> {
        let file = if let Some(file) = self.file.take() {
            file
        } else {
            let file = OpenOptions::new().create(true).append(true).open(path)?;
            if file.metadata()?.len() > self.len {
                file.set_len(self.len)?;
            }
            file
        };
        Ok(self.file.insert(file))
    }

    /// Streams `records` then `bytes` to a file beside the log, synced, then renames it over the log: a crash leaves
    /// the old log or the new one, and a failed write nothing beside it.
    fn replace(&mut self, path: &Path, records: &[Arc<[u8]>], bytes: &[u8]) -> io::Result<()> {
        self.file = None;
        let mut part = path.as_os_str().to_owned();
        part.push(".part");
        let written = File::create(&part).and_then(|mut file| {
            write_all(&mut file, records, bytes)?;
            stitch_sdk::sync(&file)?;
            drop(file);
            std::fs::rename(&part, path)
        });
        if let Err(error) = written {
            let _ = std::fs::remove_file(&part);
            return Err(error);
        }
        self.len = whole_len(records, bytes);
        #[cfg(test)]
        {
            self.writes += 1;
        }
        Ok(())
    }
}

/// Writes `records` then `bytes` with no copy: one system call for up to `IOV_MAX` of them.
fn write_all(file: &mut File, records: &[Arc<[u8]>], bytes: &[u8]) -> io::Result<()> {
    let mut slices: Vec<IoSlice<'_>> = records
        .iter()
        .map(|record| IoSlice::new(record))
        .chain([IoSlice::new(bytes)])
        .collect();
    let mut slices = &mut slices[..];
    // Drops the empty slices in front.
    IoSlice::advance_slices(&mut slices, 0);
    while !slices.is_empty() {
        match file.write_vectored(slices) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(written) => IoSlice::advance_slices(&mut slices, written),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn whole_len(records: &[Arc<[u8]>], bytes: &[u8]) -> u64 {
    records
        .iter()
        .map(|record| record.len() as u64)
        .sum::<u64>()
        + bytes.len() as u64
}

fn run() {
    loop {
        let mut queue = queue();
        while queue.work.is_empty() {
            queue.parked = true;
            queue = WAKE.wait(queue).unwrap_or_else(PoisonError::into_inner);
            #[cfg(test)]
            if queue.work.is_empty() {
                IDLE_WAKEUPS.fetch_add(1, Ordering::Relaxed);
            }
        }
        let mut work = std::mem::take(&mut queue.failed);
        let was_failing = !work.is_empty();
        for newer in std::mem::take(&mut queue.work) {
            match work
                .iter_mut()
                .find(|older| Arc::ptr_eq(&older.slot, &newer.slot))
            {
                Some(older) => older.take(newer),
                None => work.push(newer),
            }
        }
        let handed = queue.handed;
        drop(queue);
        let mut error = None;
        work.retain_mut(|work| {
            // A log its store closed is never written: its file or directory may be gone. Closing waits for a
            // write in flight, which holds the log.
            if Arc::strong_count(&work.slot) == 1 {
                return false;
            }
            let failed = work.write();
            let kept = failed.is_some();
            if let Some(failed) = failed {
                error.get_or_insert(failed);
            }
            kept
        });
        let failing = !work.is_empty();
        let mut queue = self::queue();
        queue.failed = work;
        queue.written = handed;
        let waiting = queue.waiting > 0;
        drop(queue);
        if waiting {
            DONE.notify_all();
        }
        if failing != was_failing {
            let listeners = LISTENERS.lock().unwrap_or_else(PoisonError::into_inner);
            for (_, listener) in &listeners.1 {
                listener(error.as_ref().filter(|_| failing));
            }
        }
    }
}

/// Waits for what was handed over: before the process exits, say.
pub extern "C" fn drain() {
    let handed = queue().handed;
    wait(handed);
}

fn wait(handed: u64) {
    let mut queue = queue();
    queue.waiting += 1;
    queue = DONE
        .wait_while(queue, |queue| queue.written < handed)
        .unwrap_or_else(PoisonError::into_inner);
    queue.waiting -= 1;
}

impl Log {
    /// The log at `path`, whose first `len` bytes are whole records.
    pub fn new(path: PathBuf, len: u64) -> Self {
        Self {
            slot: Arc::new(Slot {
                path,
                disk: Mutex::new(Disk {
                    file: None,
                    len,
                    synced: None,
                    #[cfg(test)]
                    writes: 0,
                }),
            }),
            compacted: len,
            appended: 0,
        }
    }

    /// Has `put` add to the log's work, a new one when none is queued.
    #[expect(unsafe_code, reason = "atexit is a C call")]
    fn hand(&self, sync: bool, put: impl FnOnce(&mut Work)) -> u64 {
        let mut queue = queue();
        if !queue.started {
            std::thread::Builder::new()
                .name("lilo-store-log".into())
                .spawn(run)
                .expect("the log writer thread");
            // SAFETY: `drain` is a plain function that outlives the process.
            unsafe { libc::atexit(drain) };
            queue.started = true;
        }
        let at = if let Some(at) = queue
            .work
            .iter()
            .position(|work| Arc::ptr_eq(&work.slot, &self.slot))
        {
            at
        } else {
            queue.work.push(Work {
                slot: Arc::clone(&self.slot),
                records: Vec::new(),
                // Room for the records of a round: growing from empty would reallocate on the caller.
                bytes: Vec::with_capacity(4096),
                whole: false,
                sync: false,
            });
            queue.work.len() - 1
        };
        let work = &mut queue.work[at];
        work.sync |= sync;
        put(work);
        queue.handed += 1;
        // Under the lock: the writer cannot take this work and park again before the wakeup, which would find nothing.
        if queue.parked {
            queue.parked = false;
            WAKE.notify_one();
        }
        queue.handed
    }

    /// Whether the log outgrew twice its last whole hand-over and `floor`: its store should then hand it over whole.
    pub fn due(&self, floor: u64) -> bool {
        self.compacted + self.appended > 2 * self.compacted.max(floor)
    }

    /// Has `encode` put records at the end of the log, straight into what the writer takes next; with `sync`, the
    /// writer syncs the log after them, without waiting for it.
    pub fn append(&mut self, sync: bool, encode: impl FnOnce(&mut Vec<u8>)) {
        let mut appended = 0;
        self.hand(sync, |work| {
            let before = work.bytes.len();
            encode(&mut work.bytes);
            appended = work.bytes.len() - before;
        });
        self.appended += appended as u64;
    }

    /// Hands `record` over, to go at the end of the log: the store's own, shared with no copy.
    pub fn append_shared(&mut self, record: Arc<[u8]>) {
        self.appended += record.len() as u64;
        self.hand(false, |work| work.share(record));
    }

    /// Hands over `records` then `bytes` as the whole log, in place of every append before. The records are the
    /// store's own, shared: the writer writes them with no copy.
    pub fn replace(&mut self, records: Vec<Arc<[u8]>>, bytes: Vec<u8>) {
        self.compacted = whole_len(&records, &bytes);
        self.appended = 0;
        self.hand(false, |work| {
            work.records = records;
            work.bytes = bytes;
            work.whole = true;
        });
    }

    /// Waits for the writer to write and sync what was handed over, directory included: a migration's caller may then
    /// drop its copy.
    pub fn sync(&self) -> io::Result<()> {
        wait(self.hand(true, |_| {}));
        let mut disk = self
            .slot
            .disk
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        disk.synced.take().unwrap_or(Ok(()))
    }

    /// How many writes reached the file, once what was handed over is written.
    #[cfg(test)]
    pub fn writes(&self) -> usize {
        drain();
        self.slot.disk.lock().unwrap().writes
    }

    /// The log's length after its last whole hand-over.
    #[cfg(test)]
    pub const fn compacted(&self) -> u64 {
        self.compacted
    }
}

impl Drop for Log {
    /// Waits for what was handed over: a store closed has its log written.
    fn drop(&mut self) {
        let queue = queue();
        // Only work handed over and not written yet holds the slot too.
        if Arc::strong_count(&self.slot) > 1 {
            let handed = queue.handed;
            drop(queue);
            wait(handed);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lilo-log-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn concurrent_appends_keep_each_threads_order_and_what_arrives_together_is_one_write() {
        let dir = temp_dir("order");
        let mut a = Log::new(dir.join("a"), 0);
        let b = Mutex::new(Log::new(dir.join("b"), 0));
        // The writer stalls on `a` while `b`'s appends arrive: they go out together.
        let slot = Arc::clone(&a.slot);
        let stalled = slot.disk.lock().unwrap();
        a.append(false, |out| out.extend_from_slice(b"a"));
        thread::scope(|scope| {
            for thread in 0..4u8 {
                let b = &b;
                scope.spawn(move || {
                    for at in 0..250u8 {
                        b.lock()
                            .unwrap()
                            .append(false, |out| out.extend_from_slice(&[thread, at]));
                    }
                });
            }
        });
        drop(stalled);
        let b = b.into_inner().unwrap();
        b.sync().unwrap();
        assert!(b.writes() <= 2, "{} writes", b.writes());
        let bytes = std::fs::read(dir.join("b")).unwrap();
        assert_eq!(bytes.len(), 4 * 250 * 2);
        let mut next = [0u8; 4];
        for record in bytes.chunks(2) {
            let thread = usize::from(record[0]);
            assert_eq!(record[1], next[thread], "thread {thread}'s order");
            next[thread] += 1;
        }
        assert_eq!(std::fs::read(dir.join("a")).unwrap(), b"a");
        drop((a, b));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_compaction_takes_the_place_of_every_append_before_it_and_none_after() {
        let dir = temp_dir("compact");
        let path = dir.join("log");
        // A store: each change appends a byte, every 50th rewrites the whole instead, under the store's lock.
        let store = Mutex::new((Log::new(path.clone(), 0), 0usize));
        thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..500 {
                        let mut store = store.lock().unwrap();
                        store.1 += 1;
                        if store.1.is_multiple_of(50) {
                            let whole = vec![1; store.1];
                            store.0.replace(Vec::new(), whole);
                        } else {
                            store.0.append(false, |out| out.push(1));
                        }
                    }
                });
            }
        });
        let (mut log, count) = store.into_inner().unwrap();
        log.append(false, |out| out.push(2));
        drop(log);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), count + 1);
        assert_eq!(bytes.last(), Some(&2));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_whole_log_streams_its_shared_records_then_its_bytes_and_is_due_past_twice_its_size() {
        let dir = temp_dir("whole");
        let path = dir.join("log");
        let mut log = Log::new(path.clone(), 0);
        let big: Arc<[u8]> = vec![7; 3 * 64 * 1024].into();
        log.replace(vec![Arc::from(&b"ab"[..]), Arc::clone(&big)], b"c".to_vec());
        log.append(false, |out| out.extend_from_slice(b"d"));
        assert!(!log.due(4));
        log.append(false, |out| out.resize(out.len() + 3 * 64 * 1024 + 4, 0));
        assert!(log.due(4), "past twice its last whole hand-over");
        log.sync().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..2], b"ab");
        assert_eq!(bytes[2..2 + big.len()], *big);
        assert_eq!(&bytes[2 + big.len()..4 + big.len()], b"cd");
        assert!(!dir.join("log.part").exists());
        drop(log);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn shared_records_and_bytes_handed_over_together_keep_their_order() {
        let dir = temp_dir("shared");
        let path = dir.join("log");
        let mut log = Log::new(path.clone(), 0);
        // The writer stalls on the log while the appends arrive: they go out together.
        let slot = Arc::clone(&log.slot);
        let stalled = slot.disk.lock().unwrap();
        log.append(false, |out| out.extend_from_slice(b"a"));
        log.append_shared(Arc::from(&b"b"[..]));
        log.append(false, |out| out.extend_from_slice(b"c"));
        log.append_shared(Arc::from(&b"d"[..]));
        drop(stalled);
        log.sync().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"abcd");
        drop((log, slot));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_closed_log_is_written_and_a_torn_tail_is_cut_off_first() {
        let dir = temp_dir("drain");
        let path = dir.join("log");
        std::fs::write(&path, b"whole-torn").unwrap();
        let mut log = Log::new(path.clone(), 5);
        for at in 0..100u8 {
            log.append(false, |out| out.push(at));
        }
        drop(log);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..5], b"whole");
        assert_eq!(bytes[5..], (0..100).collect::<Vec<u8>>());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_sync_returns_once_written_or_with_the_writes_error() {
        let dir = temp_dir("sync");
        let path = dir.join("log");
        let mut log = Log::new(path.clone(), 0);
        log.replace(Vec::new(), b"whole".to_vec());
        log.append(false, |out| out.extend_from_slice(b"+1"));
        log.sync().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"whole+1");
        let mut missing = Log::new(dir.join("missing").join("log"), 0);
        missing.append(false, |out| out.extend_from_slice(b"lost"));
        assert_eq!(missing.sync().unwrap_err().kind(), io::ErrorKind::NotFound);
        drop((log, missing));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_closed_log_that_failed_is_never_written_again() {
        let dir = temp_dir("closed");
        let path = dir.join("later").join("log");
        let mut log = Log::new(path.clone(), 0);
        log.append(false, |out| out.extend_from_slice(b"lost"));
        assert!(log.sync().is_err());
        drop(log);
        std::fs::create_dir(dir.join("later")).unwrap();
        let mut other = Log::new(dir.join("other"), 0);
        other.append(false, |out| out.extend_from_slice(b"next"));
        other.sync().unwrap();
        assert!(!path.exists(), "written after it closed");
        drop(other);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_writer_wakes_only_for_work() {
        let dir = temp_dir("idle");
        let mut log = Log::new(dir.join("log"), 0);
        for at in 0..20u8 {
            log.append(false, |out| out.push(at));
            // The writer parks after each sync, so each append wakes it.
            log.sync().unwrap();
        }
        drop(log);
        assert_eq!(IDLE_WAKEUPS.load(Ordering::Relaxed), 0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
