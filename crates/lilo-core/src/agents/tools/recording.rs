//! What a tab shows after each action, saved as one animated PNG: the frames are the engine's own PNGs, repacked.
use super::{Answer, Content, ToolError, Work, computer::unbase64};
use std::{
    collections::HashMap,
    fs,
    sync::{Mutex, MutexGuard, PoisonError},
};

/// A recording that never stops keeps its latest frames.
const FRAMES: usize = 300;

/// The frames of each tab, and whether it still records.
type Tabs = HashMap<i64, (bool, Vec<Vec<u8>>)>;

#[derive(Debug, Default)]
pub struct Recordings(Mutex<Tabs>);

impl Recordings {
    fn tabs(&self) -> MutexGuard<'_, Tabs> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds what the tab shows now, if it records.
    pub fn frame(&self, work: &Work<'_>) {
        let Some(tab) = work.call.tab() else { return };
        if !self.tabs().get(&tab).is_some_and(|(on, _)| *on) {
            return;
        }
        let Ok(shot) = work.capture(false, None) else {
            return;
        };
        if let Some((_, frames)) = self.tabs().get_mut(&tab) {
            if frames.len() >= FRAMES {
                frames.remove(0);
            }
            frames.push(unbase64(&shot));
        }
    }

    pub fn forget(&self, tab: i64) {
        self.tabs().remove(&tab);
    }

    pub fn run(&self, work: &Work<'_>, downloads: &std::path::Path) -> Answer {
        let tab = work.call.tab().unwrap_or_default();
        match work.call.text("action") {
            Some("start_recording") => {
                self.tabs().insert(tab, (true, Vec::new()));
                self.frame(work);
                Content::text("Recording started")
            }
            Some("stop_recording") => {
                let mut tabs = self.tabs();
                let count = tabs.get_mut(&tab).map_or(0, |(on, frames)| {
                    *on = false;
                    frames.len()
                });
                drop(tabs);
                Content::text(format!("Recording stopped with {count} frames"))
            }
            Some("clear") => {
                self.forget(tab);
                Content::text("Frames cleared")
            }
            Some("export") => {
                let frames = self.tabs().remove(&tab).map(|(_, frames)| frames);
                let frames = frames
                    .filter(|frames| !frames.is_empty())
                    .ok_or_else(|| ToolError::new("Nothing recorded: start_recording first"))?;
                let given = work.call.text("filename").unwrap_or("lilo-recording.gif");
                let name = given.rsplit('/').next().unwrap_or_default();
                let name = name.strip_suffix(".gif").unwrap_or(name);
                let mut file = downloads.join(format!("{name}.png"));
                for again in 1.. {
                    if !file.exists() {
                        break;
                    }
                    file = downloads.join(format!("{name}-{again}.png"));
                }
                fs::create_dir_all(downloads)
                    .and_then(|()| fs::write(&file, animated(&frames)))
                    .map_err(|_| ToolError::new(format!("Could not write {}", file.display())))?;
                Content::text(format!(
                    "Saved {} frames to {}, an animated PNG",
                    frames.len(),
                    file.display()
                ))
            }
            _ => Err(ToolError::new(
                "action must be start_recording, stop_recording, export or clear",
            )),
        }
    }
}

fn crc(parts: &[&[u8]]) -> u32 {
    let mut crc = u32::MAX;
    for byte in parts.iter().copied().flatten() {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = crc >> 1 ^ if crc & 1 == 1 { 0xEDB8_8320 } else { 0 };
        }
    }
    !crc
}

fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
    out.extend_from_slice(&u32::try_from(data.len()).unwrap_or(u32::MAX).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc(&[kind, data]).to_be_bytes());
}

/// The kind and data of each chunk.
fn chunks(png: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut found = Vec::new();
    let mut rest = png.get(8..).unwrap_or_default();
    while let Some(length) = rest.get(..4).and_then(|length| length.try_into().ok()) {
        let end = 8 + u32::from_be_bytes(length) as usize;
        let (Some(kind), Some(data)) = (rest.get(4..8), rest.get(8..end)) else {
            break;
        };
        found.push((kind, data));
        rest = rest.get(end + 4..).unwrap_or_default();
    }
    found
}

/// Two frames a second, over and over. A frame of another size or format than the first is left out: one file holds one.
fn animated(frames: &[Vec<u8>]) -> Vec<u8> {
    let header = |frame: &[u8]| frame.get(16..29).map(<[u8]>::to_vec);
    let first = frames
        .first()
        .and_then(|frame| header(frame))
        .unwrap_or_default();
    let frames: Vec<_> = frames
        .iter()
        .filter(|frame| header(frame).as_deref() == Some(&first))
        .collect();
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &first);
    let count = u32::try_from(frames.len()).unwrap_or(u32::MAX);
    chunk(&mut out, b"acTL", &[count.to_be_bytes(), [0; 4]].concat());
    let mut order = 0_u32;
    for (at, frame) in frames.iter().enumerate() {
        let mut control = order.to_be_bytes().to_vec();
        control.extend_from_slice(first.get(..8).unwrap_or_default());
        control.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 2, 0, 0]);
        chunk(&mut out, b"fcTL", &control);
        order += 1;
        for (kind, data) in chunks(frame) {
            if at == 0 && (kind == b"PLTE" || kind == b"IDAT") {
                chunk(&mut out, kind, data);
            } else if kind == b"IDAT" {
                chunk(&mut out, b"fdAT", &[&order.to_be_bytes(), data].concat());
                order += 1;
            }
        }
    }
    chunk(&mut out, b"IEND", b"");
    out
}

#[test]
fn frames_of_one_size_make_one_animated_png() {
    let png = |size: u8, data: &[u8]| {
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        chunk(
            &mut out,
            b"IHDR",
            &[0, 0, 0, size, 0, 0, 0, 1, 8, 6, 0, 0, 0],
        );
        chunk(&mut out, b"IDAT", data);
        chunk(&mut out, b"IEND", b"");
        out
    };
    let made = animated(&[png(2, b"a"), png(3, b"b"), png(2, b"c")]);
    let made = chunks(&made);
    let kinds: Vec<_> = made
        .iter()
        .map(|(kind, _)| String::from_utf8_lossy(kind))
        .collect();
    assert_eq!(
        kinds,
        ["IHDR", "acTL", "fcTL", "IDAT", "fcTL", "fdAT", "IEND"]
    );
    assert_eq!(made[1].1, [0, 0, 0, 2, 0, 0, 0, 0]);
    assert_eq!(made[4].1.len(), 26);
    assert_eq!(made[5].1, b"\0\0\0\x02c");
    assert_eq!(crc(&[b"IEND"]), 0xAE42_6082);
}
