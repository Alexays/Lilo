//! The stores' logs, written by one thread per process. A store encodes its records and hands them over, so its caller
//! makes no syscall; the thread writes what was handed over together in one write per log, in order, unsynced like a WAL
//! commit under synchronous=NORMAL: a crash of the app loses at most what was not written yet, a power cut the last
//! writes. A compaction hands over the whole log, which takes the place of every append handed over before it and
//! replaces the file, synced. The thread sleeps on a condition with no timer, and the process's exit waits for it.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use stitch_sdk::replace_file;

#[derive(Debug)]
pub struct Log(Arc<Slot>);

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

/// One log's work: what was handed over since the writer last took it.
#[derive(Debug)]
struct Work {
    slot: Arc<Slot>,
    bytes: Vec<u8>,
    /// `bytes` is the whole log.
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
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue {
    work: Vec::new(),
    failed: Vec::new(),
    handed: 0,
    written: 0,
    started: false,
});
static WAKE: Condvar = Condvar::new();
static DONE: Condvar = Condvar::new();
/// The writer's wakeups that found nothing to do.
#[cfg(test)]
static IDLE_WAKEUPS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn queue() -> MutexGuard<'static, Queue> {
    QUEUE.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Work {
    /// Takes in what was handed over after it.
    fn take(&mut self, bytes: Vec<u8>, whole: bool, sync: bool) {
        if whole || (self.bytes.is_empty() && !self.whole) {
            self.bytes = bytes;
            self.whole |= whole;
        } else {
            self.bytes.extend_from_slice(&bytes);
        }
        self.sync |= sync;
    }

    /// Writes it, and whether that failed.
    fn write(&self) -> bool {
        let mut disk = self
            .slot
            .disk
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let result = disk.write(&self.slot.path, &self.bytes, self.whole, self.sync);
        let failed = result.is_err();
        if self.sync {
            disk.synced = Some(result);
        }
        failed
    }
}

impl Disk {
    fn write(&mut self, path: &Path, bytes: &[u8], whole: bool, sync: bool) -> io::Result<()> {
        if whole {
            self.file = None;
            replace_file(path, &[bytes], true)?;
            self.len = bytes.len() as u64;
            #[cfg(test)]
            {
                self.writes += 1;
            }
        }
        let file = if let Some(file) = &mut self.file {
            file
        } else {
            let file = OpenOptions::new().create(true).append(true).open(path)?;
            if file.metadata()?.len() > self.len {
                file.set_len(self.len)?;
            }
            self.file.insert(file)
        };
        if !whole && !bytes.is_empty() {
            if let Err(error) = file.write_all(bytes) {
                // Reopened by the next write, which cuts off what this one wrote.
                self.file = None;
                return Err(error);
            }
            self.len += bytes.len() as u64;
            #[cfg(test)]
            {
                self.writes += 1;
            }
        }
        if sync {
            stitch_sdk::sync(file)?;
            // A compaction's rename too.
            stitch_sdk::sync(&File::open(
                path.parent().unwrap_or_else(|| Path::new(".")),
            )?)?;
        }
        Ok(())
    }
}

fn run() {
    loop {
        let mut queue = queue();
        while queue.work.is_empty() {
            queue = WAKE.wait(queue).unwrap_or_else(PoisonError::into_inner);
            #[cfg(test)]
            if queue.work.is_empty() {
                IDLE_WAKEUPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        let mut work = std::mem::take(&mut queue.failed);
        for newer in std::mem::take(&mut queue.work) {
            match work
                .iter_mut()
                .find(|older| Arc::ptr_eq(&older.slot, &newer.slot))
            {
                Some(older) => older.take(newer.bytes, newer.whole, newer.sync),
                None => work.push(newer),
            }
        }
        let handed = queue.handed;
        drop(queue);
        // A log its store dropped is not tried again: a fold may have removed its file.
        work.retain(|work| work.write() && Arc::strong_count(&work.slot) > 1);
        let mut queue = self::queue();
        queue.failed = work;
        queue.written = handed;
        drop(queue);
        DONE.notify_all();
    }
}

/// Waits for what was handed over: before the process exits, say.
pub extern "C" fn drain() {
    let handed = queue().handed;
    wait(handed);
}

fn wait(handed: u64) {
    drop(
        DONE.wait_while(queue(), |queue| queue.written < handed)
            .unwrap_or_else(PoisonError::into_inner),
    );
}

impl Log {
    /// The log at `path`, whose first `len` bytes are whole records.
    pub fn new(path: PathBuf, len: u64) -> Self {
        Self(Arc::new(Slot {
            path,
            disk: Mutex::new(Disk {
                file: None,
                len,
                synced: None,
                #[cfg(test)]
                writes: 0,
            }),
        }))
    }

    #[expect(unsafe_code, reason = "atexit is a C call")]
    fn hand(&self, bytes: Vec<u8>, whole: bool, sync: bool) -> u64 {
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
        let idle = queue.work.is_empty();
        match queue
            .work
            .iter_mut()
            .find(|work| Arc::ptr_eq(&work.slot, &self.0))
        {
            Some(work) => work.take(bytes, whole, sync),
            None => queue.work.push(Work {
                slot: Arc::clone(&self.0),
                bytes,
                whole,
                sync,
            }),
        }
        queue.handed += 1;
        // Under the lock: the writer cannot take this work and park again before the wakeup, which would find nothing.
        if idle {
            WAKE.notify_one();
        }
        queue.handed
    }

    /// Hands `records` over, to go at the end of the log.
    pub fn append(&self, records: Vec<u8>) {
        self.hand(records, false, false);
    }

    /// Hands `bytes` over as the whole log, in place of every append before.
    pub fn replace(&self, bytes: Vec<u8>) {
        self.hand(bytes, true, false);
    }

    /// Waits for the writer to write and sync what was handed over, directory included: a migration's caller may then
    /// drop its copy.
    pub fn sync(&self) -> io::Result<()> {
        wait(self.hand(Vec::new(), false, true));
        let mut disk = self.0.disk.lock().unwrap_or_else(PoisonError::into_inner);
        disk.synced.take().unwrap_or(Ok(()))
    }
}

impl Drop for Log {
    /// Waits for what was handed over: a store closed has its log written.
    fn drop(&mut self) {
        let queue = queue();
        // Only work handed over and not written yet holds the slot too.
        if Arc::strong_count(&self.0) > 1 {
            let handed = queue.handed;
            drop(queue);
            wait(handed);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::thread;

    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lilo-log-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn writes(log: &Log) -> usize {
        log.0.disk.lock().unwrap().writes
    }

    #[test]
    fn concurrent_appends_keep_each_threads_order_and_what_arrives_together_is_one_write() {
        let dir = temp_dir("order");
        let (a, b) = (Log::new(dir.join("a"), 0), Log::new(dir.join("b"), 0));
        // The writer stalls on `a` while `b`'s appends arrive: they go out together.
        let stalled = a.0.disk.lock().unwrap();
        a.append(b"a".to_vec());
        thread::scope(|scope| {
            for thread in 0..4u8 {
                let b = &b;
                scope.spawn(move || {
                    for at in 0..250u8 {
                        b.append(vec![thread, at]);
                    }
                });
            }
        });
        drop(stalled);
        b.sync().unwrap();
        assert!(writes(&b) <= 2, "{} writes", writes(&b));
        let bytes = std::fs::read(dir.join("b")).unwrap();
        assert_eq!(bytes.len(), 4 * 250 * 2);
        let mut next = [0u8; 4];
        for record in bytes.chunks(2) {
            let thread = usize::from(record[0]);
            assert_eq!(record[1], next[thread], "thread {thread}'s order");
            next[thread] += 1;
        }
        assert_eq!(std::fs::read(dir.join("a")).unwrap(), b"a");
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
                            store.0.replace(whole);
                        } else {
                            store.0.append(vec![1]);
                        }
                    }
                });
            }
        });
        let (log, count) = store.into_inner().unwrap();
        log.append(vec![2]);
        drop(log);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), count + 1);
        assert_eq!(bytes.last(), Some(&2));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_closed_log_is_written_and_a_torn_tail_is_cut_off_first() {
        let dir = temp_dir("drain");
        let path = dir.join("log");
        std::fs::write(&path, b"whole-torn").unwrap();
        let log = Log::new(path.clone(), 5);
        for at in 0..100u8 {
            log.append(vec![at]);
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
        let log = Log::new(path.clone(), 0);
        log.replace(b"whole".to_vec());
        log.append(b"+1".to_vec());
        log.sync().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"whole+1");
        let missing = Log::new(dir.join("missing").join("log"), 0);
        missing.append(b"lost".to_vec());
        assert_eq!(missing.sync().unwrap_err().kind(), io::ErrorKind::NotFound);
        drop(missing);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_writer_wakes_only_for_work() {
        let dir = temp_dir("idle");
        let log = Log::new(dir.join("log"), 0);
        for at in 0..20u8 {
            log.append(vec![at]);
            // The writer parks after each sync, so each append wakes it.
            log.sync().unwrap();
        }
        drop(log);
        assert_eq!(IDLE_WAKEUPS.load(Ordering::Relaxed), 0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
