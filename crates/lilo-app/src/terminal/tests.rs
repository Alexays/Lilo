use super::*;
use lilo_store::settings::Settings;
use std::{
    collections::BTreeMap,
    process::Command,
    sync::mpsc::{Receiver, channel},
    time::Instant,
};

/// A session that runs a script of its own, in a folder of its own.
fn run(name: &str, script: &str, snapshot: Option<Vec<u8>>) -> (Arc<Session>, PathBuf) {
    let dir = std::env::temp_dir().join(format!("lilo-terminal-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let settings = Arc::new(Settings::open(&dir, "settings").unwrap().0);
    let mut command = Command::new("/bin/sh");
    command.args(["-c", script]);
    let launch = Launch {
        folder: dir.clone(),
        snapshot,
        ..Launch::default()
    };
    let session = Session::run(1, command, launch, settings).unwrap();
    (session, dir)
}

/// Hears the answer to a request for a frame.
fn asks(session: &Arc<Session>, ask: &str) -> Receiver<Option<String>> {
    let (answer, answers) = channel();
    session.frame(&json::parse(ask).unwrap(), move |frame| {
        let _ = answer.send(frame);
    });
    answers
}

/// The next frame. No main loop runs the timer of a drawing on hold here.
fn drawn(session: &Arc<Session>, ask: &str) -> String {
    let answers = asks(session, ask);
    loop {
        match answers.recv_timeout(Duration::from_millis(5)) {
            Ok(frame) => return frame.unwrap(),
            Err(_) => session.draw(),
        }
    }
}

/// What the page keeps of the frames it gets.
#[derive(Default)]
struct Mirror {
    seen: Option<u64>,
    epoch: u64,
    top: u64,
    end: u64,
    known: BTreeMap<u64, String>,
    marks: usize,
    frames: usize,
}

impl Mirror {
    fn ask(&self, size: &str) -> String {
        let seen = self.seen.map_or(-1, |seen| i64::try_from(seen).unwrap());
        format!(r#"{{"seen":{seen},"dark":true{size}}}"#)
    }

    fn take(&mut self, frame: &str) {
        let frame = json::parse(frame).unwrap();
        let number = |key| u64::try_from(frame.get(key).unwrap().as_i64().unwrap()).unwrap();
        if number("epoch") != self.epoch || self.seen.is_none() {
            self.known.clear();
            self.epoch = number("epoch");
        }
        self.known
            .retain(|line, _| !(self.top..number("from")).contains(line));
        for line in frame.get("lines").unwrap().as_array().unwrap() {
            let line = line.as_array().unwrap();
            let at = u64::try_from(line[0].as_i64().unwrap()).unwrap();
            self.known.insert(at, line[1].as_str().unwrap().to_owned());
        }
        self.top = number("first") + number("history");
        self.end = self.top + number("rows");
        self.seen = Some(number("seq"));
        self.marks += frame
            .get("marks")
            .map_or(0, |marks| marks.as_array().unwrap().len());
        self.frames += 1;
    }

    fn next(&mut self, session: &Arc<Session>, size: &str) {
        self.take(&drawn(session, &self.ask(size)));
    }

    fn screen(&self) -> Vec<&str> {
        let row = |line| {
            self.known
                .get(&line)
                .expect("every row of the screen is known")
        };
        (self.top..self.end)
            .map(|line| row(line).as_str())
            .collect()
    }

    /// Follows the frames until a row starts with `wanted`.
    fn until(&mut self, session: &Arc<Session>, wanted: &str) {
        let late = Instant::now() + Duration::from_secs(20);
        while !self.screen().iter().any(|row| row.starts_with(wanted)) {
            assert!(Instant::now() < late, "{:?}", self.screen());
            self.next(session, "");
        }
    }
}

fn say_to(session: &Arc<Session>, events: &str) {
    session.input(&json::parse(events).unwrap());
}

#[test]
fn a_page_gets_the_rows_that_changed_and_types_back() {
    let (session, dir) = run(
        "types",
        "stty -echo; printf 'one\\ntwo\\n'; read a; printf \"got $a\"; read b",
        None,
    );
    let mut page = Mirror::default();
    page.next(&session, r#","cols":40,"rows":5,"width":400,"height":100"#);
    page.until(&session, "two");
    assert_eq!(page.screen().len(), 5);
    say_to(
        &session,
        r#"[["k","KeyH","h","h",0,0,false,false],["t","\u00e9"],["k","Enter","","",0,0,false,false]]"#,
    );
    page.until(&session, "got h\u{e9}");
    // Nothing is sent twice.
    session.stir(false);
    let frame = drawn(&session, &page.ask(""));
    assert!(
        frame.contains(r#""lines":[]"#) && !frame.contains("style"),
        "{frame}"
    );
    // A line break in a paste is asked about, as no program reads whole pastes here: it is not sent.
    say_to(&session, r#"[["p","a\nb"]]"#);
    say_to(
        &session,
        r#"[["p","last"],["k","Enter","","",0,0,false,false]]"#,
    );
    let left = Instant::now() + Duration::from_secs(20);
    while session.screen().status.state != State::Exited {
        assert!(Instant::now() < left);
        thread::sleep(Duration::from_millis(5));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_later_request_takes_the_place_of_one_that_waits() {
    let (session, dir) = run("waits", "sleep 60", None);
    let mut page = Mirror::default();
    page.next(&session, "");
    let first = asks(&session, &page.ask(""));
    assert!(first.try_recv().is_err(), "nothing to draw");
    // The page resized: its request asks for another size, and is answered at once.
    page.next(&session, r#","cols":30,"rows":4,"width":300,"height":80"#);
    assert_eq!(page.screen().len(), 4);
    assert_eq!(first.recv().unwrap(), None);
    let last = asks(&session, &page.ask(""));
    session.leave();
    assert_eq!(last.recv().unwrap(), None);
    session.end();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_program_that_holds_the_screen_shows_it_whole() {
    let script = "stty -echo; printf 'ready'; read a; printf '\\033[?2026hhalf'; sleep 0.05; \
        printf 'whole\\033[?2026l'; sleep 60";
    let (session, dir) = run("holds", script, None);
    let mut page = Mirror::default();
    page.next(&session, "");
    page.until(&session, "ready");
    let answers = asks(&session, &page.ask(""));
    session.write(b"\n".to_vec());
    let frame = answers.recv_timeout(Duration::from_secs(20));
    page.take(&frame.unwrap().unwrap());
    assert_eq!(page.screen()[0], "readyhalfwhole");
    session.end();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_flood_draws_what_is_there_at_the_end_in_few_frames() {
    let script = "i=0; while [ $i -lt 40000 ]; do echo \"line $i\"; i=$((i+1)); done; printf 'end'; sleep 60";
    let (session, dir) = run("flood", script, None);
    let mut page = Mirror::default();
    page.next(&session, "");
    let late = Instant::now() + Duration::from_mins(1);
    while !page.screen().contains(&"end") {
        assert!(Instant::now() < late);
        page.next(&session, "");
        // What a page takes to draw one.
        thread::sleep(Duration::from_millis(8));
    }
    assert_eq!(page.screen().concat(), session.lines().concat());
    assert!(page.frames < 5000, "{} frames", page.frames);
    // The history comes when it is scrolled to.
    let rows = format!(r#"{{"from":{},"to":{}}}"#, page.top - 3, page.top);
    let rows = session.rows(&json::parse(&rows).unwrap());
    assert_eq!(
        json::parse(&rows)
            .unwrap()
            .get("lines")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert!(session.text().ends_with("line 39999\nend"));
    let (query, count, index) = session.find(Some(("LINE 3999", false)), false);
    // The history no longer holds line 3999 itself.
    assert_eq!((&*query, count, index), ("LINE 3999", 10, 9));
    assert_eq!(session.find(None, true).2, 8);
    assert_eq!(session.find(None, false).2, 9);
    assert_eq!(session.find(None, false).2, 0);
    assert_eq!(session.find(Some(("LINE 3999", true)), false).1, 0);
    session.end();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_match_goes_on_where_the_width_cut_its_line() {
    let script = "read a; printf 'one needle two\\nneed\\nle\\ndone'; sleep 60";
    let (session, dir) = run("wraps", script, None);
    let mut page = Mirror::default();
    page.next(&session, r#","cols":8,"rows":9,"width":80,"height":90"#);
    say_to(&session, r#"[["k","Enter","","",0,0,false,false]]"#);
    page.until(&session, "done");
    assert_eq!(session.find(Some(("Needle", false)), false).1, 1);
    let frame = drawn(&session, &page.ask(""));
    let row = page.known.iter().find(|(_, row)| *row == "one need");
    let row = *row.unwrap().0;
    let found = format!(r#""asks":[{{"find":[{row},4,{},2]}}]"#, row + 1);
    assert!(frame.contains(&found), "{found} in {frame}");
    session.end();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_program_that_reads_a_password_is_known_until_it_has_it() {
    let script = "stty -echo; printf 'Password:'; read a; stty echo; printf 'thanks'; sleep 60";
    let (session, dir) = run("secret", script, None);
    let mut page = Mirror::default();
    page.next(&session, "");
    page.until(&session, "Password:");
    assert!(session.screen().status.secret);
    say_to(
        &session,
        r#"[["t","hidden"],["k","Enter","","",0,0,false,false]]"#,
    );
    let late = Instant::now() + Duration::from_secs(20);
    while !session.text().contains("thanks") {
        assert!(Instant::now() < late);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!session.screen().status.secret);
    assert!(!session.text().contains("hidden"));
    session.end();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_question_before_quitting_names_three_commands_and_counts_downloads() {
    let commands = ["make", "", "vim", "ssh host", "less"].map(String::from);
    assert_eq!(quitting(&[], 0), None);
    let one = quitting(&commands[..1], 0).unwrap();
    assert!(one.contains('1') && one.contains("make"), "{one}");
    let all = quitting(&commands, 0).unwrap();
    assert!(
        all.contains('5') && all.contains("make, vim, ssh host"),
        "{all}"
    );
    assert!(!all.contains("less") && !all.contains("%@"), "{all}");
    assert!(!quitting(&commands[1..2], 0).unwrap().contains("()"));
    let both = quitting(&commands[..1], 3).unwrap();
    let lines: Vec<_> = both.lines().collect();
    assert_eq!((lines.len(), lines[0]), (2, &*one), "{both}");
    assert!(lines[1].starts_with('3'), "{both}");
}

#[test]
fn a_shell_s_marks_give_its_state_and_a_program_s_bell_waits() {
    let marks = "printf '\\033]133;A\\007$ \\033]133;C\\007out\\n\\033]133;D;3\\007'; read a; \
        printf '\\033]133;A\\007$ \\033]133;C\\007\\033]0;\\342\\234\\263 Agent\\007\\007'; read a; sleep 60";
    let (session, dir) = run("marks", marks, None);
    let wait = |ready: &dyn Fn(&Status) -> bool| {
        let late = Instant::now() + Duration::from_secs(20);
        loop {
            let status = session.screen().status.clone();
            if ready(&status) {
                return status;
            }
            assert!(Instant::now() < late, "{status:?}");
            thread::sleep(Duration::from_millis(5));
        }
    };
    let failed = wait(&|status| status.state == State::Failed);
    assert_eq!(
        (failed.exit_code, failed.started_at, state(&failed)),
        (3, 0, "failed")
    );
    assert!(failed.unread, "no window shows it");
    session.write(b"\n".to_vec());
    let asked = wait(&|status| status.asked_at > 0);
    assert_eq!((title(&asked).as_str(), state(&asked)), ("Agent", "busy"));
    session.write(b"\n".to_vec());
    assert_eq!(
        session.screen().status.asked_at,
        0,
        "an answer ends the wait"
    );
    let mut page = Mirror::default();
    page.next(&session, "");
    assert_eq!(page.marks, 1);
    session.end();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_screen_is_read_as_it_is_or_compressed() {
    let dir = std::env::temp_dir().join(format!("lilo-screens-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("closed.snapshot");
    // One stored block of six bytes, then the end of the stream.
    for bytes in [&b"screen"[..], b"bvx-\x06\0\0\0screenbvx$"] {
        fs::write(&file, bytes).unwrap();
        assert_eq!(kept_screen(&file).as_deref(), Some(&b"screen"[..]));
    }
    fs::write(&file, "bvx-\x06").unwrap();
    assert_eq!(kept_screen(&file), None);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_screen_comes_back_over_a_new_shell() {
    let (session, dir) = run("kept", "printf 'before'; sleep 60", None);
    let mut page = Mirror::default();
    page.next(&session, "");
    page.until(&session, "before");
    let file = dir.join("kept.snapshot");
    session.save(&file).unwrap();
    session.end();
    let kept = fs::read(&file).unwrap();
    let (session, again) = run("again", "printf 'after'; sleep 60", Some(kept));
    let mut page = Mirror::default();
    page.next(&session, "");
    page.until(&session, "after");
    let text = session.text();
    let restored = say("Restored from the last session");
    let places = ["before", &*restored, "after"].map(|part| text.find(part));
    assert!(places.is_sorted() && places[0].is_some(), "{text}");
    session.end();
    for dir in [dir, again] {
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn a_page_is_served_with_its_colors_and_font() {
    let (session, dir) = run("page", "sleep 60", None);
    let page = answer(&session, "", &Value::Null);
    let html = String::from_utf8(page.body).unwrap();
    assert!(html.contains("--c255:#") && html.contains("--size:13px") && !html.contains("{style}"));
    assert_eq!(answer(&session, "nothing", &Value::Null).status, 404);
    session.end();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn titles_times_and_paths_read_as_one_writes_them() {
    let mut status = Status {
        folder: Some("/tmp/project".into()),
        ..Status::default()
    };
    assert_eq!(title(&status), "project");
    (status.state, status.command) = (State::Busy, "make test".into());
    assert_eq!(title(&status), "make test");
    assert_eq!(state(&status), "waiting");
    assert_eq!([5.4, 62., 7300.].map(duration), ["5s", "1m 2s", "2h 1m"]);
    assert_eq!(
        session::decoded("host/a%20b%C3%A9"),
        PathBuf::from("/a b\u{e9}")
    );
    assert_eq!(session::decoded("/50%"), PathBuf::from("/50%"));
    let files = ["/tmp/a b's.txt", "/tmp/\u{e9}-1.txt"].map(PathBuf::from);
    assert_eq!(typed(&files), "/tmp/a\\ b\\'s.txt /tmp/\u{e9}-1.txt ");
    crate::words::speak(Some("en"));
    let items = context_menu(false);
    assert!(matches!(&items[0], MenuItem::Item { enabled: false, .. }));
    let title = |item: &MenuItem| match item {
        MenuItem::Item { title, .. } => title.clone(),
        _ => "-".into(),
    };
    let titles: Vec<_> = items.iter().map(title).collect();
    assert_eq!(titles, ["Copy", "Paste", "Select All", "-", "Clear Screen"]);
}
