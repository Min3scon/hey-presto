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
            // Each one is a request. A number waits that many seconds.
            show(&p, move |p| for t in &a[1..] { match t.parse() { Ok(s) => std::thread::sleep(std::time::Duration::from_secs(s)), _ => p.run_once(t) } })?;
        }
        Some("play") => {
            let p = app::App::new(true)?;
            p.warm();
            let wav = a[1].clone();
            show(&p, move |p| {
                let (q, h) = (p.clone(), p.clone());
                if let Err(e) = ears::replay(wav.as_ref(), &app::model_dir(), move |t| q.quick(t), move |x| h.heard(x)) { println!("{e}") }
                p.wait();
            })?;
        }
        // Listens to the microphone for a few seconds and prints what it hears.
        Some("hear") if a.len() == 1 => {
            println!("{:?}", ears::microphones());
            let _on = ears::listen(&app::model_dir(), "", |t| instant::parse(t).is_some(), |x| if let ears::Heard::Final(t, _) = x { println!("heard: {t}") }, |e| println!("{e}"))?;
            println!("listening");
            std::thread::sleep(std::time::Duration::from_secs(9));
        }
        // Only prints what it hears, and does nothing about it.
        Some("hear") => std::thread::scope(|s| for (_, f) in a[1..].iter().enumerate().inspect(|x| if x.0 == 0 { os::load_apps() }) {
            s.spawn(move || {
                let name = f.clone();
                let r = ears::replay(f.as_ref(), &app::model_dir(), |t| instant::parse(t).is_some(), move |x| if let ears::Heard::Final(t, at) = x { println!("{:>4} ms  {}  {t}  (for us: {})", at.elapsed().as_millis(), name.rsplit(['/', '\\']).next().unwrap_or(""), instant::for_us(&t, false)) });
                if let Err(e) = r { println!("{e}") }
            });
        }),
        Some("see") => {
            let v = act::View::now();
            print!("{}", v.describe(true));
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
    os::run(os::Hooks { paint: Box::new(move |k, room| x.paint(k, room)), click: Box::new(move |h| y.click(h)), place: Box::new(move |at| z.place(at)) })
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
