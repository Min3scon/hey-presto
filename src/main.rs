#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod act;
mod app;
mod brain;
mod ears;
mod gpt;
mod grid;
mod instant;
mod local;
mod marks;
mod names;
mod os;
mod pack;
mod services;
mod tube;
mod ui;

fn main() -> anyhow::Result<()> {
    os::init();
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        // Testing from a terminal: say it, play a recording of it, or show what Presto sees.
        Some("do") => {
            let p = app::App::new(true)?;
            if cfg!(feature = "page") { p.warm(); for t in &a[1..] { match t.parse() { Ok(s) => std::thread::sleep(std::time::Duration::from_secs(s)), _ => p.run_once(t) } } return Ok(()) }
            // Each one is a request. A number waits that many seconds.
            show(&p, move |p| for t in &a[1..] { match t.parse() { Ok(s) => std::thread::sleep(std::time::Duration::from_secs(s)), _ => p.run_once(t) } })?;
        }
        Some("play") => {
            let p = app::App::new(true)?;
            p.warm();
            let wav = a[1].clone();
            show(&p, move |p| {
                let (n, q, h) = (p.clone(), p.clone(), p.clone());
                if let Err(e) = ears::replay(wav.as_ref(), &app::model_dir(), move || n.expect(), move |t| q.quick(t), move |x| h.heard(x)) { println!("{e}") }
                p.wait();
            })?;
        }
        // Listens to the microphone for a few seconds and prints what it hears.
        Some("hear") if a.len() == 1 => {
            println!("{:?}", ears::microphones());
            let names = names_for_test();
            let _on = ears::listen(&app::model_dir(), "", move || names.clone(), |t| instant::parse(t).is_some(), |x| if let ears::Heard::Final(t, _) = x { println!("heard: {t}") }, |e| println!("{e}"))?;
            println!("listening");
            std::thread::sleep(std::time::Duration::from_secs(9));
        }
        // Only prints what it hears, and does nothing about it.
        Some("hear") => { let names = names_for_test(); std::thread::scope(|s| for f in &a[1..] {
            let names = names.clone();
            s.spawn(move || {
                let name = f.clone();
                let r = ears::replay(f.as_ref(), &app::model_dir(), move || names.clone(), |t| instant::parse(t).is_some(), move |x| if let ears::Heard::Final(t, at) = x { println!("{:>4} ms  {}  {t}  (for us: {})", at.elapsed().as_millis(), name.rsplit(['/', '\\']).next().unwrap_or(""), instant::for_us(&t, false)) });
                if let Err(e) = r { println!("{e}") }
            });
        }) }
        // Used by the packaging scripts: pack FOLDER_WITH_THE_MODEL FOLDER_TO_MAKE.
        Some("pack") => match &a[1..] {
            [from, to] => pack::model(from.as_ref(), to.as_ref())?,
            [from, to, part] => pack::part(from.as_ref(), to.as_ref(), part)?,
            _ => anyhow::bail!("pack FROM TO"),
        },
        // Shows what each line of a file would be taken for, without doing any of it.
        Some("sort") => {
            os::load_apps();
            for l in std::fs::read_to_string(&a[1])?.lines() {
                let (now, rest) = instant::steps(l);
                println!("{l}\n    at once: {now:?}\n    AI: {}", if rest.is_empty() || !instant::maybe(l, false) { "-" } else { &rest });
            }
        }
        // Draws one of each mark for a few seconds.
        Some("mark") => show(&app::App::new(true)?, |_| {
            std::thread::sleep(std::time::Duration::from_millis(1500)); // nothing can be shown until the window is up
            let s = os::screens()[0];
            let (x, y) = (s[0] + (s[2] - s[0]) / 4, s[1] + (s[3] - s[1]) / 3);
            marks::draw("circle", [x, y, x + 260, y + 50], &[], "A circle", "", s);
            marks::draw("arrow", [x + 500, y, x + 640, y + 40], &[], "An arrow", "blue", s);
            marks::draw("", [x, y + 260, x + 640, y + 400], &[], "Hello from Presto", "green", s);
            std::thread::sleep(std::time::Duration::from_secs(8));
        })?,
        // How long each part of looking takes, over and over. Only looks.
        Some("slow") => for i in 0..a.get(1).and_then(|n| n.parse().ok()).unwrap_or(20) {
            let t = std::time::Instant::now();
            let w = os::windows();
            let t1 = t.elapsed().as_millis();
            let n = os::look().elements.len();
            let t2 = t.elapsed().as_millis();
            let _ = os::screens().iter().filter_map(|s| os::pixels(*s, 1280)).count();
            println!("{i}: windows {t1} ms, {n} controls in {} ms, pictures {} ms, in front: {}", t2 - t1, t.elapsed().as_millis() - t2, w.iter().find(|w| w.front).map_or("", |w| w.title.as_str()));
            std::thread::sleep(std::time::Duration::from_millis(120));
        },
        Some("see") => {
            let v = act::View::now();
            print!("{}", v.describe(true, ""));
            if let Some(f) = a.get(1) { for (i, p) in v.pictures().iter().enumerate() { std::fs::write(format!("{f}{i}.jpg"), p)? } }
            let t = std::time::Instant::now();
            let r: Vec<_> = v.areas().into_iter().flat_map(os::read_text).collect();
            println!("words in pictures, {} ms: {}", t.elapsed().as_millis(), r.iter().map(|x| x.0.as_str()).collect::<Vec<_>>().join(" "));
            for _ in 0..3 { let t = std::time::Instant::now(); let n = act::View::front().screen.elements.len(); let f = t.elapsed().as_millis(); let all = act::View::now().screen.elements.len(); println!("looked at {n} controls in {f} ms, {all} on all screens in {} ms", t.elapsed().as_millis() - f) }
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

/// Stands in for the screen: the lines of the file PRESTO_NAMES points to, and the installed apps.
fn names_for_test() -> std::sync::Arc<Vec<String>> {
    os::load_apps();
    let screen = std::env::var_os("PRESTO_NAMES").and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    std::sync::Arc::new(names::collect(screen.lines(), &os::app_names()))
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
