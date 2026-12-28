#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod act;
mod app;
mod brain;
mod ears;
mod instant;
mod os;
mod tube;
mod ui;

fn main() -> anyhow::Result<()> {
    os::init();
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        // Testing from a terminal: say it, play a recording of it, or show what Presto sees.
        Some("do") => {
            let p = app::App::new(true)?;
            let text = a[1..].join(" ");
            show(&p, move |p| p.run_once(&text))?;
        }
        Some("play") => {
            let p = app::App::new(true)?;
            let wav = a[1].clone();
            show(&p, move |p| {
                let (q, h) = (p.clone(), p.clone());
                if let Err(e) = ears::replay(wav.as_ref(), &app::model_dir(), move |t| q.quick(t), move |x| h.heard(x)) { println!("{e}") }
                p.wait();
            })?;
        }
        Some("see") => {
            let v = act::View::now();
            print!("{}", v.describe());
            if let (Some(f), Some(p)) = (a.get(1), v.picture()) { std::fs::write(f, p)? }
        }
        _ => {
            if !os::only_one() { return Ok(()) }
            let p = app::App::new(false)?;
            p.on();
            window(&p)?;
            p.off();
        }
    }
    Ok(())
}

fn window(p: &std::sync::Arc<app::App>) -> anyhow::Result<()> {
    let (x, y, z) = (p.clone(), p.clone(), p.clone());
    os::run(os::Hooks { paint: Box::new(move |k| x.paint(k)), click: Box::new(move |h| y.click(h)), place: Box::new(move |at| z.place(at)) })
}

/// Shows the bar while a test runs, then closes.
fn show(p: &std::sync::Arc<app::App>, f: impl FnOnce(&std::sync::Arc<app::App>) + Send + 'static) -> anyhow::Result<()> {
    let q = p.clone();
    std::thread::spawn(move || {
        f(&q);
        std::thread::sleep(std::time::Duration::from_millis(400));
        os::quit();
    });
    window(p)
}
