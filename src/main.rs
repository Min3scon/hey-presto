#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod act;
mod app;
mod brain;
mod ears;
mod instant;
mod os;
mod ui;

fn main() -> anyhow::Result<()> {
    os::init();
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        // Testing from a terminal: say it, play a recording of it, or show what Presto sees.
        Some("do") => { app::App::new(true)?.run_once(&a[1..].join(" ")) }
        Some("play") => {
            let p = app::App::new(true)?;
            let (q, h) = (p.clone(), p.clone());
            ears::replay(a[1].as_ref(), &app::model_dir(), move |t| q.quick(t), move |x| h.heard(x))?;
            p.wait();
        }
        Some("see") => print!("{}", act::View::now().describe()),
        _ => {
            if !os::only_one() { return Ok(()) }
            let p = app::App::new(false)?;
            let (x, y, z) = (p.clone(), p.clone(), p.clone());
            p.on();
            os::run(os::Hooks { paint: Box::new(move |k| x.paint(k)), click: Box::new(move |h| y.click(h)), place: Box::new(move |at| z.place(at)) })?;
            p.off();
        }
    }
    Ok(())
}
