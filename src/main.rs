#![forbid(unsafe_code)]

mod look;
mod popup;
mod state;

use std::path::PathBuf;

use headroom::disk;
use rune::{App, AppSpec, Tray, TrayEvent, TrayItem, TraySpec, WindowOptions};

use state::{S, Settings};

pub const ID: &str = "app.headroom.mac";

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

fn main() {
    if std::env::args().any(|word| word == "report") {
        return state::report();
    }
    let headless = rune::is_headless();
    if !headless {
        rune::set_app_id(ID);
        if !rune::single_instance(ID) {
            return;
        }
    }
    let settings = if headless { Settings::sample() } else { Settings::load() };
    let spec = AppSpec::<S> {
        min_size: Some((popup::WIDTH, popup::HEIGHT)),
        on_key: Some(popup::on_key),
        scenes: popup::SCENES,
        ..AppSpec::new("Headroom", (popup::WIDTH, popup::HEIGHT), || unreachable!("init is given below"), popup::view)
    };
    // It takes keys without taking the place of the app in front.
    let app = App::new(spec).window_options(WindowOptions::launcher_panel()).accessory().windowless().release_gpu_when_closed();
    let me = app.handle();
    let ready = me.clone();
    app.init(move || S::new(settings, me))
        .on_focus(|s, focused, tx| {
            // Opened by a click, it goes away like a menu. Opened by itself, it stays until it is dealt with.
            if !focused && s.clicked && s.deleting.is_none() {
                s.closed();
                tx.close_window();
            }
        })
        .on_ready(move |_| {
            if headless {
                return;
            }
            let ask = state::watch(ready.clone());
            let events = ready.clone();
            ready.update(move |s, _| {
                s.ask = Some(ask);
                let menu = ["Open", "Quit Headroom"].map(|word| TrayItem::Action { id: word.into(), label: word.into(), enabled: true });
                let spec = TraySpec::new(ID, "Headroom", look::menu_bar_icon()).tooltip("Headroom").menu(menu.into());
                s.tray = Tray::new(spec, move |event| match event {
                    TrayEvent::Activate { .. } => events.update(|s, _| s.toggle()),
                    TrayEvent::Menu(id) if id == "Open" => events.update(|s, _| s.open(true)),
                    TrayEvent::Menu(_) => events.quit(),
                    _ => {}
                })
                .ok();
                if let Ok((free, total)) = disk::free(&home()) {
                    s.space(free, total);
                }
            });
        })
        .run();
}
