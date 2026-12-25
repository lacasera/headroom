use headroom::alert::GB;
use headroom::rules::Row;
use rune::{Cx, El, Key, KeyEvent, Tx, col, el, row, text};
use rune_kit_core::{Button, ButtonVariant, Checkbox, ControlSize, Kit, SegmentedControl, Switch};

use crate::look;
use crate::state::{LIMITS, S, size};

pub const WIDTH: f32 = 400.0;
pub const HEIGHT: f32 = 560.0;

pub fn on_key(s: &mut S, key: &KeyEvent, tx: &mut Tx) -> bool {
    if key.key != Key::Escape && !key.is_command('w') {
        return false;
    }
    if s.sure {
        s.sure = false;
    } else {
        s.closed();
        tx.close_window();
    }
    true
}

fn small(k: &Kit, words: impl Into<String>) -> El {
    text(words.into()).font(k.ty.text_xsmall).color(k.c.text_muted)
}

fn body(k: &Kit, words: impl Into<String>) -> El {
    text(words.into()).font(k.ty.text_small).color(k.c.text_base)
}

fn round(k: &Kit, icon: &'static rune::Icon, label: String, press: impl Fn(&mut S, &mut Tx) + 'static) -> El {
    row().role("button").label(label).focusable(true).size(28.0, 28.0).center().radius(7.0).hover(k.c.border_weak).on_press(press).child(rune::icon(icon, 16.0).color(k.c.text_muted))
}

fn line(s: &S, k: &Kit, one: &Row) -> El {
    let key = one.key.clone();
    let tick = if one.deletable {
        Checkbox::new(s.ticked(one)).label(format!("Delete {}", one.name)).hide_label().on_toggle(move |s: &mut S| s.tick(&key)).build(k)
    } else {
        el().size(0.0, 16.0)
    };
    let words = col().grow(1.0).w(0.0).min_w(0.0).gap(1.0).child(body(k, one.name.clone()).max_lines(1)).child(small(k, one.note.clone()).max_lines(2));
    // The words tick the box too, so there is less to aim at.
    let same = one.key.clone();
    let words = if one.deletable { words.on_press(move |s: &mut S| s.tick(&same)) } else { words };
    let show = one.show.clone();
    let about = row()
        .w_full()
        .gap(10.0)
        .items_center()
        .py(7.0)
        .child(tick)
        .child(words)
        .child(text(size(one.bytes)).font(k.ty.text_small.features("'tnum' 1")).color(k.c.text_base))
        .child(round(k, &look::SHOW, format!("Show {} in Finder", one.name), move |s, _| {
            if rune::reveal_path(&show).is_err() {
                s.message = Some("Finder couldn't open that folder.".into());
            }
        }));
    about.key(format!("row {}", one.key))
}

fn part(s: &S, k: &Kit, title: &str, note: &str, rows: &[&Row]) -> El {
    let head = col().gap(1.0).pb(4.0).child(text(title).font(k.ty.text_small_medium).color(k.c.text_base).role("heading")).child(small(k, note));
    col().w_full().child(head).children(rows.iter().map(|one| line(s, k, one)))
}

fn foot(s: &S, k: &Kit) -> El {
    let folders: usize = s.chosen().map(|row| row.paths.len()).sum();
    let bytes = s.chosen().map(|row| row.bytes).sum();
    let words = |count: usize| if count == 1 { "1 folder".to_owned() } else { format!("{count} folders") };
    let button = |label: String, look: ButtonVariant| Button::new(label).variant(look).control_size(ControlSize::Large);
    if let Some((done, all)) = s.deleting {
        return row().w_full().h(36.0).items_center().child(body(k, format!("Deleting… {done} of {}", words(all))));
    }
    if s.sure {
        return col().w_full().gap(8.0).child(body(k, format!("Delete {} for good? This skips the Trash.", words(folders)))).child(
            row()
                .w_full()
                .gap(8.0)
                .justify_end()
                .child(button("Cancel".into(), ButtonVariant::Outline).on_press(|s: &mut S, _: &mut Tx| s.sure = false).build(k).key("cancel"))
                .child(button(format!("Delete {}", size(bytes)), ButtonVariant::Contrast).on_press(|s: &mut S, _: &mut Tx| s.delete()).build(k).key("delete")),
        );
    }
    let label = if folders == 0 { "Delete…".to_owned() } else { format!("Delete {}…", size(bytes)) };
    row()
        .w_full()
        .gap(12.0)
        .items_center()
        .justify_between()
        .child(small(k, if s.scanning { "Still looking…".to_owned() } else if folders == 0 { "Nothing ticked".to_owned() } else { format!("{} ticked", words(folders)) }))
        .child(button(label, ButtonVariant::Contrast).disabled(folders == 0).on_press(|s: &mut S, _: &mut Tx| s.sure = true).build(k).key("ask"))
}

pub fn view(s: &S, cx: &mut Cx<S>) -> El {
    let dark = cx.system_dark();
    let k = &look::kit(dark);
    let low = s.is_low();
    let title = rune::TextStyle { size: 22.0, line_height: 28.0, ..k.ty.ui_medium };
    let ink = if low { look::low(dark) } else { k.c.text_base };
    let head = row()
        .w_full()
        .items_center()
        .justify_between()
        .child(text(format!("{} left", size(s.free))).font(title).color(ink).role("heading"))
        .child(round(k, &look::CLOSE, "Close".into(), |s, tx| {
            s.closed();
            tx.close_window();
        }));
    let full = WIDTH - 40.0;
    let used = if s.total == 0 { 0.0 } else { (1.0 - s.free as f64 / s.total as f64) as f32 };
    let bar = el().w_full().h(6.0).radius(3.0).fill(k.c.border_weak).child(el().h(6.0).w(full * used).radius(3.0).fill(ink));
    let mut top = col().w_full().gap(8.0).px(20.0).pt(16.0).pb(12.0).child(head).child(bar);
    if let Some(message) = &s.message {
        top = top.child(body(k, message.clone()).color(look::good(dark)).role("status"));
    }

    let (safe, others): (Vec<&Row>, Vec<&Row>) = s.rows.iter().partition(|row| row.deletable);
    let mut list = col().w_full().gap(18.0).px(20.0).py(14.0);
    if !safe.is_empty() {
        list = list.child(part(s, k, "Safe to delete", "Your tools make or download these again when needed.", &safe));
    }
    if !others.is_empty() {
        list = list.child(part(s, k, "Look first", "These can hold your work, so Headroom only shows them.", &others));
    }
    if s.rows.is_empty() {
        list = list.child(body(k, if s.scanning { "Looking for what takes space…" } else { "Nothing big to delete." }));
    }
    let list = col().key("list").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec::default()).child(list);

    let names = LIMITS.map(|limit| format!("{limit} GB"));
    let limits = SegmentedControl::new(&names, LIMITS.iter().position(|limit| *limit == s.limit))
        .key("limit")
        .label("Warn me below")
        .fit()
        .on_pick(|s: &mut S, at, _| s.set_limit(LIMITS[at]))
        .build(k);
    let choice = |label: &str, control: El| row().w_full().items_center().justify_between().min_h(30.0).child(small(k, label)).child(control);
    let settings = col()
        .w_full()
        .gap(4.0)
        .child(choice("Warn me below", limits))
        .child(choice("Open when I log in", Switch::new(s.at_login).key("login").label("Open when I log in").hide_label().on_toggle(|s: &mut S| s.set_at_login()).build(k)));
    let rule = || el().w_full().h(1.0).fill(k.c.border_weak);

    col()
        .w_full()
        .h_full()
        .radius(14.0)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_weak)
        .child(top)
        .child(rule())
        .child(list)
        .child(rule())
        .child(col().w_full().px(20.0).py(12.0).child(foot(s, k)))
        .child(rule())
        .child(col().w_full().px(20.0).pt(6.0).pb(10.0).child(settings))
}

type Scene = (&'static str, fn(&mut S));

/// Made-up finds, for drawing the popup without a window.
pub const SCENES: &[Scene] = &[
    ("low", |s| sample(s, 12)),
    ("sure", |s| {
        sample(s, 12);
        s.sure = true;
    }),
    ("deleting", |s| {
        sample(s, 12);
        s.deleting = Some((3, 9));
    }),
    ("freed", |s| {
        sample(s, 46);
        s.rows.retain(|row| !row.ticked);
        s.message = Some("Freed 34 GB.".into());
    }),
    // The real list from this home folder's last scan. Deleting in it is real.
    ("real", |s| {
        s.finds = crate::state::Settings::load().finds;
        s.rows = headroom::rules::rows(&s.finds);
    }),
    ("first", |s| {
        sample(s, 12);
        s.rows.clear();
        s.scanning = true;
    }),
];

fn sample(s: &mut S, free: u64) {
    (s.free, s.total) = (free * GB + GB / 2, 494 * GB);
    let row = |name: &str, note: &str, tenths: u64, deletable, ticked| Row { key: name.into(), name: name.into(), note: note.into(), deletable, ticked, bytes: tenths * GB / 10, paths: vec![name.into()], show: name.into() };
    s.rows = vec![
        row("Xcode build files", "The next build makes them again.", 88, true, true),
        row("Gradle downloads", "Downloaded again when needed.", 68, true, true),
        row("old-website-with-a-very-long-folder-name-from-2024", "Not used for 5 months. Packages and PHP packages (2 folders).", 31, true, true),
        row("npm downloads", "Downloaded again when needed.", 22, true, true),
        row("online-shop", "Used today. Packages and iOS packages (4 folders).", 191, true, false),
        row("delivery-app", "Not used for 2 days. Android build. Check for anything to keep.", 62, true, false),
        row("Docker", "Holds databases too. Clean up inside Docker.", 228, false, false),
    ];
}
