use super::*;

const GREEN: Rgb = Rgb { r: 0, g: 200, b: 0 };

fn terminal(cols: u16, rows: u16) -> Terminal {
    Terminal::new(cols, rows, 1 << 20).unwrap()
}

fn texts(terminal: &mut Terminal) -> Vec<String> {
    let extent = terminal.extent();
    (0..extent.history + extent.rows)
        .map(|y| terminal.line(y).unwrap().text)
        .collect()
}

#[test]
fn a_row_draws_its_styles_links_and_wide_characters() {
    let mut term = terminal(40, 3);
    term.write(b"a<b \x1b[1;32mgreen\x1b[0m \x1b[7mback\x1b[0m   \r\n");
    let line = term.line(0).unwrap();
    assert_eq!(line.text, "a<b green back");
    assert_eq!(
        line.html,
        r#"a&lt;b <span class="b " style="color:var(--c2);">green</span> <span class="r " style="">back</span>"#
    );
    term.write("\x1b]8;;https://example.com/?a=1&b\"\x1b\\link\x1b]8;;\x1b\\ \u{4f60}\u{2192}\u{e9}\u{2500}".as_bytes());
    let line = term.line(1).unwrap();
    assert_eq!(line.text, "link \u{4f60}\u{2192}\u{e9}\u{2500}");
    assert_eq!(
        line.html,
        "<a data-u=\"https://example.com/?a=1&amp;b&quot;\">link</a> <b>\u{4f60}</b><u>\u{2192}</u>\u{e9}\u{2500}"
    );
    term.write(b"\r\n\x1b[48;2;1;2;3mx\x1b[K");
    let line = term.line(2).unwrap();
    assert!(line.html.contains("background:#010203;"), "{}", line.html);
    assert!(line.html.contains(&" ".repeat(39)), "{}", line.html);
    for y in 0..3 {
        let full = term.line(y).unwrap();
        assert_eq!(term.line_html(y), Some((full.html, full.wrapped)));
        assert_eq!(term.line_text(y), Some((full.text, full.wrapped)));
    }
}

#[test]
fn lines_keep_their_numbers_while_output_scrolls() {
    let mut term = terminal(20, 4);
    term.write(b"0\r\n1\r\n");
    let start = term.extent();
    assert_eq!((start.first, start.history, start.rows), (0, 0, 4));
    for line in 2..40 {
        term.write(format!("{line}\r\n").as_bytes());
    }
    let scrolled = term.extent();
    let text = |term: &Terminal, extent: &Extent, line: u64| {
        let row = usize::try_from(line - extent.first).unwrap();
        term.line(row).unwrap().text
    };
    assert_eq!(text(&term, &scrolled, 30), "30");
    // Old lines go, and the others keep their numbers.
    term.keep(1);
    let mut last = scrolled;
    for line in 40..40000 {
        term.write(format!("{line}\r\n").as_bytes());
        if line % 1000 == 0 {
            last = term.extent();
        }
    }
    let kept = term.extent();
    assert_eq!(kept.epoch, last.epoch);
    assert!(kept.first > 0, "{kept:?}");
    let bottom = kept.first + kept.history as u64;
    assert_eq!(text(&term, &kept, bottom), "39997");
    assert_eq!(bottom - (last.first + last.history as u64), 999);
    // Another width or another screen starts over.
    term.resize(30, 4, 0, 0);
    let wider = term.extent();
    assert_ne!(wider.epoch, kept.epoch);
    term.write(b"\x1b[?1049h");
    assert!(term.alternate());
    assert_ne!(term.extent().epoch, wider.epoch);
}

#[test]
fn a_shell_tells_its_commands() {
    let mut term = terminal(20, 4);
    let events =
        term.write(b"\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07a\r\nb\r\n\x1b]133;D;3\x07");
    assert_eq!(
        events,
        [Event::Prompt, Event::Started(None), Event::Ended(Some(3))]
    );
    let extent = term.extent();
    assert_eq!(term.commands(&extent, 0), []);
    term.write(b"\x1b]133;A\x07$ ");
    let extent = term.extent();
    let ran = term.commands(&extent, 0);
    let ran = ran.first().unwrap();
    assert_eq!((ran.prompt, ran.output, ran.last, ran.exit), (0, 1, 2, 3));
    assert_eq!(term.commands(&extent, ran.id), []);
    assert!(term.line(0).unwrap().prompt);
}

#[test]
fn the_output_tells_titles_folders_and_notifications() {
    let mut term = terminal(20, 4);
    let events = term.write(
        b"\x1b]2;build\x07\x1b]7;file://host/tmp/a%20b\x07\x07\x1b]777;notify;Done;All good\x07\x1b[6n",
    );
    let (title, body) = ("Done".into(), "All good".into());
    assert_eq!(
        events,
        [
            Event::Title,
            Event::Folder,
            Event::Bell,
            Event::Notification { title, body },
            Event::Reply(b"\x1b[1;1R".to_vec()),
        ]
    );
    assert_eq!(term.title(), "build");
    assert_eq!(term.folder(), "file://host/tmp/a%20b");
}

#[test]
fn a_snapshot_brings_back_the_screen_and_its_history() {
    let mut term = terminal(20, 3);
    for line in 0..50 {
        term.write(format!("\x1b[3{}mline {line}\x1b[0m\r\n", line % 8).as_bytes());
    }
    let snapshot = term.snapshot().unwrap();
    let mut back = Terminal::restore(&snapshot, 1 << 20).unwrap();
    assert_eq!(texts(&mut back), texts(&mut term));
    assert_eq!(back.line(9), term.line(9));
    assert!(Terminal::restore(b"nothing", 0).is_none());
}

#[test]
fn keys_and_pastes_follow_what_the_program_asked() {
    let mut term = terminal(20, 3);
    let key = |term: &Terminal, code, text, mods, option_is_meta| {
        let plain = (code == "KeyB").then_some('b');
        let key = Key {
            code,
            text,
            plain,
            mods,
            option_is_meta,
            ..Key::default()
        };
        String::from_utf8(term.key(&key)).unwrap()
    };
    assert_eq!(key(&term, "ArrowUp", "", 0, false), "\x1b[A");
    assert_eq!(key(&term, "KeyB", "", CONTROL, false), "\x02");
    assert_eq!(key(&term, "KeyB", "\u{222b}", ALT, false), "\u{222b}");
    assert_eq!(key(&term, "KeyB", "b", ALT, true), "\x1bb");
    assert_eq!(key(&term, "Enter", "", 0, false), "\r");
    assert_eq!(term.paste("a\nb"), b"a\rb");
    assert!(term.risky_paste("a\nb") && !term.risky_paste("ab"));
    assert_eq!(term.focus(true), b"");
    let click = Mouse {
        action: 0,
        button: Some(1),
        mods: 0,
        x: 4,
        y: 1,
    };
    assert_eq!(term.mouse(&click), b"");
    term.write(b"\x1b[?1h\x1b[?2004h\x1b[?1004h\x1b[?1000h\x1b[?1006h");
    assert_eq!(key(&term, "ArrowUp", "", 0, false), "\x1bOA");
    assert_eq!(term.paste("a\nb"), b"\x1b[200~a\nb\x1b[201~");
    assert!(!term.risky_paste("a\nb"));
    assert_eq!(term.focus(false), b"\x1b[O");
    assert!(term.tracks_mouse());
    assert_eq!(term.mouse(&click), b"\x1b[<0;5;2M");
}

#[test]
fn the_theme_gives_way_to_the_colors_of_a_program() {
    let mut term = terminal(20, 3);
    let white = Rgb {
        r: 255,
        g: 255,
        b: 255,
    };
    term.paint(Rgb::default(), white, GREEN, &[white, GREEN]);
    let (cursor, palette) = term.look();
    assert_eq!((palette.colors[1], palette.foreground), (GREEN, white));
    assert!(cursor.visible);
    term.write(b"\x1b]11;#00c800\x07\x1b[5 q\x1b[?25lab");
    let (cursor, palette) = term.look();
    assert_eq!(palette.background, GREEN);
    assert_eq!((cursor.x, cursor.visible, cursor.shape), (2, false, 0));
}

/// Run by hand: `--ignored --nocapture speed`.
#[test]
#[ignore = "a measure, not a check"]
#[expect(clippy::print_stderr, reason = "its result")]
fn speed() {
    let line = "\x1b[32m2026-01-01\x1b[0m compiled crate-name v1.2.3 in 0.42 s \u{2500} done\r\n";
    let output = line.repeat(1 << 20);
    let mut term = Terminal::new(120, 40, 10 << 20).unwrap();
    let start = std::time::Instant::now();
    for chunk in output.as_bytes().chunks(64 * 1024) {
        term.write(chunk);
    }
    let speed = output.len() as f64 / 1e6 / start.elapsed().as_secs_f64();
    let start = std::time::Instant::now();
    for _ in 0..1000 {
        let extent = term.extent();
        for row in 0..extent.rows {
            std::hint::black_box(term.line(extent.history + row));
        }
    }
    let frame = start.elapsed() / 1000;
    eprintln!("{speed:.0} MB/s, a screen as markup in {frame:?}");
}
