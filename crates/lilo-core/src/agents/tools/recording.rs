//! What a tab shows after each action, saved as an animated GIF.
use super::{Answer, Content, ToolError, Work, computer::unbase64};
use crate::agents::page::Page;
use std::{
    collections::HashMap,
    fs,
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use stitch_sdk::{json::Value, window::GifWriter};

/// A recording that never stops keeps its latest frames.
const FRAMES: usize = 300;
const SHOWN: Duration = Duration::from_millis(500);

/// The frames of each tab, as PNGs in base64, and whether it still records.
type Tabs = HashMap<i64, (bool, Vec<String>)>;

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
            frames.push(shot);
        }
    }

    pub fn forget(&self, tab: i64) {
        self.tabs().remove(&tab);
    }

    pub fn run(&self, work: &Work<'_>, downloads: &Path) -> Answer {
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
                let mut file = downloads.join(format!("{name}.gif"));
                for again in 1.. {
                    if !file.exists() {
                        break;
                    }
                    file = downloads.join(format!("{name}-{again}.gif"));
                }
                let written = save(work, &frames, &file).inspect_err(|_| {
                    let _ = fs::remove_file(&file);
                })?;
                Content::text(format!("Saved {written} frames to {}", file.display()))
            }
            _ => Err(ToolError::new(
                "action must be start_recording, stop_recording, export or clear",
            )),
        }
    }
}

/// Writes `frames` to `file` and tells how many: those of another size than the first are left out.
fn save(work: &Work<'_>, frames: &[String], file: &Path) -> Result<usize, ToolError> {
    let failed = |_| ToolError::new(format!("Could not write {}", file.display()));
    let page = work.desk.blank()?;
    let mut made: Option<(GifWriter, [u16; 2])> = None;
    let mut written = 0;
    for frame in frames {
        work.call.check()?;
        let (size, pixels) = pixels(&page, frame)?;
        let (gif, first) = if let Some(made) = &mut made {
            made
        } else {
            fs::create_dir_all(file.parent().unwrap_or(file)).map_err(failed)?;
            let gif = GifWriter::create(file, size[0], size[1]).map_err(failed)?;
            made.insert((gif, size))
        };
        if *first == size {
            gif.frame(&pixels, SHOWN).map_err(failed)?;
            written += 1;
        }
    }
    if let Some((gif, _)) = made {
        gif.finish().map_err(failed)?;
    }
    Ok(written)
}

/// The size and RGBA pixels of a PNG, as a blank page decodes it.
fn pixels(page: &Page, png: &str) -> Result<([u16; 2], Vec<u8>), ToolError> {
    // Runs of a multiple of three bytes join without padding between them.
    const DECODE: &str = "(async () => {
      const image = new Image()
      image.src = 'data:image/png;base64,PNG'
      await image.decode()
      const canvas = document.createElement('canvas')
      const [width, height] = [canvas.width = image.naturalWidth, canvas.height = image.naturalHeight]
      const context = canvas.getContext('2d')
      context.drawImage(image, 0, 0)
      const { data } = context.getImageData(0, 0, width, height)
      const parts = []
      for (let at = 0; at < data.length; at += 24576) parts.push(btoa(String.fromCharCode(...data.subarray(at, at + 24576))))
      return [width, height, parts.join('')]
    })()";
    let read = page.evaluate(&DECODE.replace("PNG", png), Duration::from_secs(10))?;
    let item = |at: usize| read.as_array()?.get(at);
    let side = |at: usize| u16::try_from(item(at)?.as_i64()?).ok();
    let sides = side(0).zip(side(1));
    let data = item(2).and_then(Value::as_str);
    let (sides, data) = sides
        .zip(data)
        .ok_or_else(|| ToolError::new("A frame could not be read"))?;
    Ok((sides.into(), unbase64(data)))
}
