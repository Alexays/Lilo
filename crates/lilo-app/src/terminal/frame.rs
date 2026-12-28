//! What a terminal's page asks for and sends. A request for a frame waits for something to draw and gets the rows that
//! changed since the last one; the page asks again once it has drawn, so a flood costs one drawing per frame.
use super::session::{Session, State};
use lilo_terminal::{ALT, Extent, Key, Mouse, Palette};
use std::{
    fmt::Write as _,
    io::Write as _,
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};
use stitch_sdk::{
    json::{self, Value},
    pty::PtySize,
    window::WindowApp,
};

/// A program that holds the screen while it draws gets no longer than this.
const HELD: Duration = Duration::from_millis(150);
/// What a program that prints a full read at a time gets to end its drawing.
const SETTLE: Duration = Duration::from_millis(3);
/// Rows given at once to a page that scrolls through the history.
const ROWS: u64 = 1000;
/// Rows searched before the output gets its turn.
const SEARCHED: usize = 2000;
const HITS: usize = 10_000;

/// What the page holds.
#[derive(Debug, Default)]
pub struct Sent {
    extent: Extent,
    /// The rows of the screen.
    rows: Vec<(String, bool)>,
    palette: Option<Palette>,
    /// The number of the last command marked.
    command: u64,
    pub style: bool,
}

/// The page's request for a frame.
pub struct Waiting {
    /// What the page has drawn, None for nothing yet.
    seen: Option<u64>,
    /// Since when there is something to draw.
    since: Option<Instant>,
    pub answer: Box<dyn FnOnce(Option<String>) + Send>,
}

/// Where a search stands.
#[derive(Clone, Debug, Default)]
pub struct Search {
    query: String,
    case: bool,
    /// The match shown.
    at: Option<Hit>,
}

/// The line and the character a match starts at, then those it ends before.
type Hit = (u64, usize, u64, usize);

/// A line of text, whatever the rows the width cut it in.
#[derive(Default)]
struct Joined {
    text: Vec<char>,
    /// The row it starts at, and where in the text each of its rows does.
    row: u64,
    rows: Vec<usize>,
}

impl Joined {
    fn place(&self, at: usize) -> (u64, usize) {
        let row = self.rows.partition_point(|&start| start <= at) - 1;
        (self.row + row as u64, at - self.rows[row])
    }

    /// Adds where `wanted` is in the line, which it empties.
    fn search(&mut self, wanted: &[char], hits: &mut Vec<Hit>) {
        let mut at = 0;
        while at < self.text.len() {
            if self.text[at..].starts_with(wanted) {
                at += wanted.len();
                let (row, column) = self.place(at - wanted.len());
                let (to, stop) = self.place(at - 1);
                hits.push((row, column, to, stop + 1));
            } else {
                at += 1;
            }
        }
        self.text.clear();
        self.rows.clear();
    }
}

fn integer(ask: &Value<'_>, key: &str) -> i64 {
    ask.get(key).and_then(Value::as_i64).unwrap_or_default()
}

/// Appends `[number,"markup",wrapped]` straight into `out` without allocating an escaped copy.
fn row(out: &mut Vec<u8>, number: u64, html: &str, wrapped: bool) {
    if !out.ends_with(b"[") {
        out.push(b',');
    }
    let _ = write!(out, "[{number},");
    json::string(out, html);
    let _ = write!(out, ",{}]", u8::from(wrapped));
}

impl super::session::Screen {
    /// The colors and the font as a style sheet.
    pub fn style(&self, palette: &Palette) -> String {
        let css = super::theme::css;
        let mut out = String::from(":root{");
        let colors = &self.look.colors;
        let _ = write!(
            out,
            "--bg:{};--fg:{};--cursor:{};--selection:{};--size:{}px;color-scheme:{};",
            css(palette.background),
            css(palette.foreground),
            css(palette.cursor.unwrap_or(colors.cursor)),
            css(colors.selection),
            self.look.size,
            if self.look.dark { "dark" } else { "light" },
        );
        // A family's name can hold no end of a string, of a rule or of the element.
        let family = self.look.font.replace(['"', '\\', '<', '\n'], "");
        if !family.is_empty() {
            let _ = write!(out, "--family:\"{family}\";");
        }
        for (at, &color) in palette.colors.iter().enumerate() {
            let _ = write!(out, "--c{at}:{};", css(color));
        }
        out.push('}');
        out
    }

    fn frame(&mut self, seq: u64, fresh: bool) -> String {
        if fresh {
            self.sent = Sent::default();
        }
        let extent = self.terminal.extent();
        let top = extent.first + extent.history as u64;
        let end = top + extent.rows as u64;
        let last = self.sent.extent;
        let last_top = last.first + last.history as u64;
        let moved = extent.epoch != last.epoch || self.sent.rows.is_empty();
        // The rows that left the screen since are part of its last drawing. After a flood the page asks for the few it
        // still shows.
        let from = if moved { top } else { last_top.min(top) };
        let from = from.max(top.saturating_sub(extent.rows as u64));
        let from = from.max(extent.first);
        let mut lines = Vec::from(*b"[");
        let mut rows = Vec::with_capacity(extent.rows);
        for number in from..end {
            let y = usize::try_from(number - extent.first).unwrap_or(usize::MAX);
            let (html, wrapped) = self.terminal.line_html(y).unwrap_or_default();
            let known = number.checked_sub(last_top).filter(|_| !moved);
            let known = known.and_then(|at| self.sent.rows.get(usize::try_from(at).ok()?));
            if known
                .is_none_or(|(old_html, old_wrapped)| *old_html != html || *old_wrapped != wrapped)
            {
                row(&mut lines, number, &html, wrapped);
            }
            if number >= top {
                rows.push((html, wrapped));
            }
        }
        let (cursor, palette) = self.terminal.look();
        let modes = u8::from(self.terminal.alternate())
            | u8::from(self.terminal.tracks_mouse()) << 1
            | u8::from(self.terminal.hears_releases()) << 2;
        let mut out = Vec::with_capacity(lines.len() + 256);
        let _ = write!(
            out,
            r#"{{"seq":{seq},"epoch":{},"first":{},"history":{},"rows":{},"from":{from},"cursor":[{},{},{},{},{}],"modes":{modes},"lines":"#,
            extent.epoch,
            extent.first,
            extent.history,
            extent.rows,
            cursor.x,
            cursor.y,
            u8::from(cursor.visible && self.status.state != State::Exited),
            u8::from(cursor.blinking),
            cursor.shape,
        );
        out.extend_from_slice(&lines);
        out.push(b']');
        if !self.sent.style || self.sent.palette != Some(palette) {
            out.extend_from_slice(br#","style":"#);
            json::string(&mut out, &self.style(&palette));
            out.extend_from_slice(br#","option":"#);
            json::string(&mut out, &self.look.option);
            self.sent.style = true;
            self.sent.palette = Some(palette);
        }
        if moved {
            self.sent.command = 0;
        }
        let commands = self.terminal.commands(&extent, self.sent.command);
        if let Some(last) = commands.last() {
            self.sent.command = last.id;
            out.extend_from_slice(br#","marks":["#);
            for (at, mark) in commands.iter().enumerate() {
                let comma = if at > 0 { "," } else { "" };
                let (prompt, output) = (mark.prompt, mark.output);
                let _ = write!(
                    out,
                    "{comma}[{prompt},{output},{},{}]",
                    mark.last, mark.exit
                );
            }
            out.push(b']');
        }
        if !self.asks.is_empty() {
            let _ = write!(out, r#","asks":[{}]"#, self.asks.join(","));
            self.asks.clear();
        }
        out.push(b'}');
        (self.sent.extent, self.sent.rows) = (extent, rows);
        String::from_utf8(out).unwrap_or_default()
    }
}

impl Session {
    /// Gives `answer` the next frame, once there is one to draw. None when a later request takes its place.
    pub fn frame(
        self: &Arc<Self>,
        ask: &Value<'_>,
        answer: impl FnOnce(Option<String>) + Send + 'static,
    ) {
        self.leave();
        let side = |key| u16::try_from(integer(ask, key)).unwrap_or(u16::MAX);
        if integer(ask, "cols") > 0 && integer(ask, "rows") > 0 {
            self.resize(PtySize {
                cols: side("cols").min(1000),
                rows: side("rows").min(1000),
                width: side("width"),
                height: side("height"),
            });
        }
        let dark = ask.get("dark").is_some_and(Value::truthy);
        let screen = self.screen();
        let (was, tint) = (screen.look.dark, screen.look.tint);
        drop(screen);
        if was != dark {
            self.restyle(dark, tint);
        }
        let mut news = self.news.lock().unwrap_or_else(PoisonError::into_inner);
        news.waiting = Some(Waiting {
            seen: u64::try_from(integer(ask, "seen")).ok(),
            since: None,
            answer: Box::new(answer),
        });
        drop(news);
        self.draw();
    }

    /// Answers the request that waits when there is something to draw, or has a timer do it when the program is not done.
    pub fn draw(self: &Arc<Self>) {
        let mut screen = self.screen();
        let mut news = self.news.lock().unwrap_or_else(PoisonError::into_inner);
        let (seq, full) = (news.seq, news.full);
        let Some(waiting) = news.waiting.as_mut().filter(|w| w.seen != Some(seq)) else {
            return;
        };
        let hold = if screen.terminal.mode(2026) {
            HELD
        } else if full {
            SETTLE
        } else {
            Duration::ZERO
        };
        let now = Instant::now();
        let due = *waiting.since.get_or_insert(now) + hold;
        if due > now {
            if news.due.is_none_or(|at| due < at) {
                news.due = Some(due);
                drop((news, screen));
                let session = Arc::clone(self);
                WindowApp::post(move || {
                    let _ = WindowApp::after(
                        due.saturating_duration_since(Instant::now()),
                        move || {
                            let mut news =
                                session.news.lock().unwrap_or_else(PoisonError::into_inner);
                            news.due = None;
                            drop(news);
                            session.draw();
                        },
                    );
                });
            }
            return;
        }
        let waiting = news.waiting.take();
        drop(news);
        if let Some(Waiting { seen, answer, .. }) = waiting {
            let frame = screen.frame(seq, seen.is_none());
            drop(screen);
            answer(Some(frame));
        }
    }

    /// Rows of the history, which no longer change.
    pub fn rows(&self, ask: &Value<'_>) -> String {
        let mut screen = self.screen();
        let extent = screen.terminal.extent();
        let number = |key| u64::try_from(integer(ask, key)).unwrap_or_default();
        let from = number("from").max(extent.first);
        let end = extent.first + (extent.history + extent.rows) as u64;
        let to = number("to").min(end).min(from.saturating_add(ROWS));
        let mut out =
            Vec::with_capacity(usize::try_from(to.saturating_sub(from)).unwrap_or(0) * 64 + 32);
        let _ = write!(out, r#"{{"epoch":{},"lines":["#, extent.epoch);
        for number in from..to {
            let y = usize::try_from(number - extent.first).unwrap_or(usize::MAX);
            if let Some((html, wrapped)) = screen.terminal.line_html(y) {
                row(&mut out, number, &html, wrapped);
            }
        }
        drop(screen);
        out.extend_from_slice(b"]}");
        String::from_utf8(out).unwrap_or_default()
    }

    /// The text of the screen and its history, rows cut by the edge joined.
    pub fn text(&self) -> String {
        let mut screen = self.screen();
        let extent = screen.terminal.extent();
        let mut out = String::new();
        for y in 0..extent.history + extent.rows {
            let (text, wrapped) = screen.terminal.line_text(y).unwrap_or_default();
            out.push_str(&text);
            if !wrapped {
                out.push('\n');
            }
        }
        drop(screen);
        out.truncate(out.trim_end().len());
        out
    }

    /// The rows of the screen.
    pub fn lines(&self) -> Vec<String> {
        let mut screen = self.screen();
        let extent = screen.terminal.extent();
        let rows = extent.history..extent.history + extent.rows;
        let rows = rows.filter_map(|y| Some(screen.terminal.line_text(y)?.0));
        let rows = rows.collect();
        drop(screen);
        rows
    }

    /// Sends what the page heard, in order: `["k",code,text,plain,mods,option,repeat,up]`, option being the side of the
    /// Option key held, `["m",action,button,mods,x,y]`, `["t",text]`, `["p",paste]` or `["f",focused]`.
    pub fn input(self: &Arc<Self>, events: &Value<'_>) {
        let mut out = Vec::new();
        for event in events.as_array().unwrap_or_default() {
            let Some(event) = event.as_array() else {
                continue;
            };
            let at = |index: usize| event.get(index).unwrap_or(&Value::Null);
            let text = |index| at(index).as_str().unwrap_or_default();
            let number = |index| at(index).as_i64().unwrap_or_default();
            let mut screen = self.screen();
            match text(0) {
                "k" => {
                    let mods = u16::try_from(number(4)).unwrap_or_default();
                    let side = if number(5) == 2 { "right" } else { "left" };
                    let option = &screen.look.option;
                    let meta = mods & ALT != 0 && (option == "both" || option == side);
                    out.extend(screen.terminal.key(&Key {
                        code: text(1),
                        text: text(2),
                        plain: text(3).chars().next(),
                        mods,
                        repeated: at(6).truthy(),
                        released: at(7).truthy(),
                        option_is_meta: meta,
                    }));
                }
                "m" => {
                    let small = |index| u16::try_from(number(index)).unwrap_or_default();
                    out.extend(screen.terminal.mouse(&Mouse {
                        action: i32::from(small(1)),
                        button: Some(i32::from(small(2))).filter(|&button| button > 0),
                        mods: small(3),
                        x: small(4),
                        y: small(5),
                    }));
                }
                "t" => out.extend_from_slice(text(1).as_bytes()),
                "p" => {
                    let pasted = text(1);
                    if screen.terminal.risky_paste(pasted) {
                        super::confirm_paste(self, pasted.to_owned());
                    } else {
                        out.extend(screen.terminal.paste(pasted));
                    }
                }
                "f" => {
                    screen.focused = at(1).truthy();
                    out.extend(screen.terminal.focus(at(1).truthy()));
                    if screen.status.secret {
                        self.tell();
                    }
                }
                _ => {}
            }
        }
        self.write(out);
    }

    /// Finds `query`, or the last one again, and has the page show the match after the last one, or before it. Gives the
    /// number of matches and which one this is, from 0.
    pub fn find(
        self: &Arc<Self>,
        query: Option<(&str, bool)>,
        backward: bool,
    ) -> (String, usize, usize) {
        let mut search = self.search.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((query, case)) = query {
            *search = Search {
                query: query.to_owned(),
                case,
                at: None,
            };
        }
        let fold = |c: char| {
            let lower = c.to_lowercase().next().unwrap_or(c);
            if search.case { c } else { lower }
        };
        let wanted: Vec<char> = search.query.chars().map(fold).collect();
        let mut hits: Vec<Hit> = Vec::new();
        let mut joined = Joined::default();
        let mut next = 0;
        while !wanted.is_empty() && hits.len() < HITS {
            let mut screen = self.screen();
            let extent = screen.terminal.extent();
            let end = extent.first + (extent.history + extent.rows) as u64;
            next = extent.first.max(next);
            if next >= end {
                break;
            }
            let from = usize::try_from(next - extent.first).unwrap_or(usize::MAX);
            let lines = (from..from.saturating_add(SEARCHED))
                .map_while(|y| screen.terminal.line_text(y))
                .collect::<Vec<_>>();
            drop(screen);
            for (text, wrapped) in lines {
                // Rows of the history can be dropped between two reads.
                if joined.row + joined.rows.len() as u64 != next {
                    joined.search(&wanted, &mut hits);
                }
                if joined.rows.is_empty() {
                    joined.row = next;
                }
                joined.rows.push(joined.text.len());
                joined.text.extend(text.chars().map(fold));
                next += 1;
                if !wrapped {
                    joined.search(&wanted, &mut hits);
                }
            }
        }
        joined.search(&wanted, &mut hits);
        // The newest output is what one looks for first.
        let index = match search.at {
            None => hits.len().saturating_sub(1),
            Some(last) if backward => {
                let before = hits.partition_point(|&hit| hit < last);
                before
                    .checked_sub(1)
                    .unwrap_or_else(|| hits.len().saturating_sub(1))
            }
            Some(last) => {
                let after = hits.partition_point(|&hit| hit <= last);
                if after < hits.len() { after } else { 0 }
            }
        };
        search.at = hits.get(index).copied();
        let found = (search.query.clone(), hits.len(), index);
        let shown = search.at;
        drop(search);
        if let Some((line, column, to, stop)) = shown {
            self.ask(format!(r#"{{"find":[{line},{column},{to},{stop}]}}"#));
        }
        found
    }
}
