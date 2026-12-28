//! Things that need no AI: recognised by their words and done straight away.
use crate::act::Action;
use crate::os;

/// Lower case, no punctuation, no "please". Says whether the user called Presto by name.
pub fn clean(said: &str) -> (bool, String) {
    let mut s: String = said.to_lowercase().chars().map(|c| if c.is_alphanumeric() || "'.%".contains(c) { c } else { ' ' }).collect();
    s = spelled(&s.split_whitespace().map(|w| w.trim_matches('.')).filter(|w| !matches!(*w, "" | "um" | "uh" | "er" | "erm")).collect::<Vec<_>>());
    let mut named = false;
    // Speech recognition hears "Presto" in a few ways.
    for n in ["hey presto", "hay presto", "hey pressed oh", "hey press to", "hey pressto", "a presto", "okay presto", "ok presto", "presto", "pressed oh"] {
        if let Some(r) = s.strip_prefix(n).filter(|r| r.is_empty() || r.starts_with(' ')) { named = true; s = r.trim().into(); break }
    }
    loop {
        let before = s.len();
        for p in ["please ", "can you ", "could you ", "would you ", "will you ", "okay ", "ok ", "right ", "so ", "now ", "then ", "just ", "and ", "i want you to ", "i need you to ", "i'd like you to ", "i want to ", "i'd like to ", "let's ", "go ahead and "] {
            if let Some(r) = s.strip_prefix(p) { s = r.into() }
        }
        for p in [" please", " for me", " now", " thanks", " thank you"] {
            if let Some(r) = s.strip_suffix(p) { s = r.into() }
        }
        if s.len() == before { return (named, s) }
    }
}

/// Joins spelled-out names back together: "m k b h d" is mkbhd.
fn spelled(w: &[&str]) -> String {
    let mut out = String::new();
    for (i, x) in w.iter().enumerate() {
        let one = |j: usize| w.get(j).is_some_and(|x| x.len() == 1);
        // Three in a row, so "play a b side" and "i a" are left alone.
        let run = one(i) && i > 0 && one(i - 1) && (one(i + 1) || (i > 1 && one(i - 2)));
        if i > 0 && !run { out.push(' ') }
        out += x;
    }
    out
}

const SITES: &[(&str, &str)] = &[
    ("youtube", "https://www.youtube.com"), ("gmail", "https://mail.google.com"), ("google", "https://www.google.com"),
    ("google maps", "https://maps.google.com"), ("maps", "https://maps.google.com"), ("google drive", "https://drive.google.com"),
    ("google docs", "https://docs.google.com"), ("google calendar", "https://calendar.google.com"), ("github", "https://github.com"),
    ("netflix", "https://www.netflix.com"), ("twitch", "https://www.twitch.tv"), ("reddit", "https://www.reddit.com"),
    ("amazon", "https://www.amazon.co.uk"), ("ebay", "https://www.ebay.co.uk"), ("bbc news", "https://www.bbc.co.uk/news"),
    ("bbc", "https://www.bbc.co.uk"), ("facebook", "https://www.facebook.com"), ("instagram", "https://www.instagram.com"),
    ("twitter", "https://x.com"), ("x", "https://x.com"), ("tiktok", "https://www.tiktok.com"), ("chatgpt", "https://chatgpt.com"),
    ("chat gpt", "https://chatgpt.com"), ("claude", "https://claude.ai"), ("grok", "https://grok.com"), ("wikipedia", "https://en.wikipedia.org"),
    ("strava", "https://www.strava.com"), ("linkedin", "https://www.linkedin.com"), ("whatsapp", "https://web.whatsapp.com"),
    ("guardian", "https://www.theguardian.com"), ("imdb", "https://www.imdb.com"), ("etsy", "https://www.etsy.com"), ("national rail", "https://www.nationalrail.co.uk"),
];

fn number(s: &str) -> Option<i32> {
    let s = s.trim().trim_end_matches('%').trim_end_matches(" percent");
    if let Ok(n) = s.parse() { return Some(n) }
    let word = |w: &str| Some(match w {
        "zero" => 0, "one" => 1, "two" => 2, "three" => 3, "four" => 4, "five" => 5, "six" => 6, "seven" => 7, "eight" => 8, "nine" => 9, "ten" => 10,
        "eleven" => 11, "twelve" => 12, "thirteen" => 13, "fourteen" => 14, "fifteen" => 15, "sixteen" => 16, "seventeen" => 17, "eighteen" => 18, "nineteen" => 19,
        "twenty" => 20, "thirty" => 30, "forty" => 40, "fifty" => 50, "sixty" => 60, "seventy" => 70, "eighty" => 80, "ninety" => 90,
        "hundred" | "full" | "max" | "maximum" => 100, "half" => 50, _ => return None,
    });
    let mut t = 0;
    for w in s.split([' ', '-']) { if w != "a" { let v = word(w)?; t = if v == 100 { 100 } else { t + v } } }
    Some(t)
}

pub fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else if b == b' ' { "+".into() } else { format!("%{b:02X}") }).collect()
}

fn url(u: impl Into<String>) -> Option<Vec<Action>> { Some(vec![Action::Url { url: u.into() }]) }
fn key(k: &str) -> Option<Vec<Action>> {
    // On a Mac the same shortcuts use the command key.
    Some(vec![Action::Key { keys: k.replace("ctrl", os::MOD) }])
}

/// Words that begin a new step after "and", or straight after a finished one.
const START: &str = " open close go play put search google type press click scroll turn set pause mute unmute make draw write tell find look switch maximise maximize minimise minimize start launch show read send copy paste save select zoom skip refresh undo take create add load bring ask choose pick guess ";

/// Are the next few words a whole command by themselves, with nothing left dangling after them?
fn command(w: &[&str]) -> bool {
    (2..=w.len().min(5)).any(|k| {
        one(&w[..k].join(" ")).is_some_and(|a| a.iter().all(|a| matches!(a, Action::Key { .. } | Action::Volume { .. } | Action::Scroll { .. } | Action::Window { .. })))
            && (w.get(k).is_none_or(|x| matches!(*x, "," | "and" | "then" | "after" | "oh") || START.contains(&format!(" {x} "))) || command(&w[k..]))
    })
}

/// Cuts "open chrome and go to youtube then play something" into its steps.
fn pieces(said: &str) -> Vec<String> {
    let text = said.to_lowercase().replace([',', ';', '!', '?'], " , ").replace(". ", " , ");
    let w: Vec<&str> = text.split_whitespace().collect();
    let (mut out, mut now) = (vec![], Vec::<&str>::new());
    let mut i = 0;
    while i < w.len() {
        let starts = |j: usize| w.get(j).is_some_and(|x| START.contains(&format!(" {x} ")));
        let gap = match w[i] {
            "," => 1,
            "and" if w.get(i + 1) == Some(&"then") => 2,
            "then" if !now.is_empty() => 1,
            "after" if w.get(i + 1) == Some(&"that") => 2,
            "and" if starts(i + 1) || command(&w[i + 1..]) => 1,
            "oh" if w.get(i + 1) == Some(&"and") => 1,
            // "open chrome go to youtube": no joining word, but the first half is already complete.
            _ if starts(i) && now.len() > 1 && one(&now.join(" ")).is_some_and(|a| a.iter().all(|a| !free(a))) => 0,
            // "search for mrbeast full screen turn it up", but not "search for how to zoom in".
            _ if now.len() > 1 && !JOINED.contains(&format!(" {} ", now[now.len() - 1])) && command(&w[i..]) && one(&now.join(" ")).is_some() => 0,
            _ => { now.push(w[i]); i += 1; continue }
        };
        if !now.is_empty() { out.push(now.join(" ")); now.clear() }
        if gap == 0 { now.push(w[i]) }
        i += gap.max(1);
    }
    if !now.is_empty() { out.push(now.join(" ")) }
    out.retain(|p| !clean(p).1.is_empty()); // "Hey Presto," and "please" aren't steps
    out
}

/// After one of these, what follows is still part of the same words.
const JOINED: &str = " to the a an of for how can you i and dont don't not never like on in my we should that will is it's let's press hit ";

/// Ends in the user's own words, so more words could still belong to it.
fn free(a: &Action) -> bool { matches!(a, Action::Type { .. } | Action::Play { .. }) || matches!(a, Action::Url { url } if url.contains("search")) }

/// The steps that can be done straight away, in order, and the words left over for the AI.
pub fn steps(said: &str) -> (Vec<Action>, String) {
    let all = pieces(said);
    if all.len() < 2 { return match one(said) { Some(a) => (a, String::new()), None => (vec![], said.into()) } }
    let mut done: Vec<Action> = vec![];
    let mut left = 0;
    // Where the last step went: "search for cats" means there.
    let (mut tube, mut other) = (false, false);
    for p in &all {
        let c = clean(p).1;
        let find = c.strip_prefix("search for ").filter(|q| !q.contains(" on "));
        if find.is_some() && other { break } // using an app's own search needs the AI
        let there = find.filter(|_| tube).map(|q| format!("search youtube for {q}"));
        let Some(a) = one(there.as_deref().unwrap_or(p)) else { break };
        for a in &a {
            match a {
                Action::Open { app } => { tube = app.to_lowercase().contains("youtube"); other = !tube && !browser(app) }
                Action::Url { url } => { tube = url.contains("youtube.com"); other = !tube && !url.starts_with("https://www.google.com") }
                Action::Play { .. } => (tube, other) = (true, false),
                _ => {}
            }
        }
        done.extend(a);
        left += 1
    }
    // Going to a page opens the browser anyway, and playing a video opens YouTube.
    let mut i = 0;
    while i + 1 < done.len() {
        let page = matches!(done[i + 1], Action::Url { .. } | Action::Play { .. });
        let tube = matches!(&done[i + 1], Action::Play { .. }) || matches!(&done[i + 1], Action::Url { url } if url.contains("youtube.com/"));
        let extra = match &done[i] {
            Action::Open { app } if tube && app.to_lowercase().contains("youtube") => true,
            Action::Open { app } => page && browser(app),
            Action::Url { url } => tube && url.trim_end_matches('/') == "https://www.youtube.com",
            _ => false,
        };
        if extra { done.remove(i); } else { i += 1 }
    }
    (done, all[left..].join(", then "))
}

/// "https://www.bbc.co.uk/news" is on "bbc.co.uk".
pub fn host(url: &str) -> &str { url.split('/').nth(2).unwrap_or("").trim_start_matches("www.") }

pub fn browser(app: &str) -> bool { ["chrome", "edge", "firefox", "safari", "brave", "opera"].iter().any(|b| app.to_lowercase().contains(b)) }

/// The first step on its own, and the rest.
pub fn cut(said: &str) -> (String, String) {
    let mut p = pieces(said);
    if p.is_empty() { return (said.into(), String::new()) }
    let first = p.remove(0);
    (first, p.join(", then "))
}

/// "Open the xqc video back up", "bring that page back": the words that say which one, or none for the last one. None if it isn't that.
pub fn again(said: &str) -> Option<Vec<String>> {
    const FILL: &str = " open reopen bring put get go load pull show play back up on to the a that this it again video videos tab tabs page window website site i we you me was were just watching reading looking at had closed shut from before earlier my which one thing last about with of and ";
    let s = clean(said).1;
    let w: Vec<&str> = s.split(' ').collect();
    let has = |l: &[&str]| w.iter().any(|x| l.contains(x));
    let back = has(&["back", "again", "earlier"]) || s.contains("just closed") || has(&["was", "were"]) && has(&["watching", "on", "reading", "looking"]);
    if !(w[0] == "reopen" || back && matches!(w[0], "open" | "bring" | "put" | "get" | "go" | "load" | "pull" | "show" | "play")) || w.len() > 14 { return None }
    if has(&["not", "don't", "dont", "if", "how", "why", "when", "call", "volume", "sound", "brightness", "top", "bottom", "start", "beginning", "end", "home", "sleep", "bed", "work", "first", "second", "third", "next", "previous", "other", "new", "music", "song", "him", "her", "them"]) { return None }
    let words: Vec<String> = w.iter().filter(|x| !FILL.contains(&format!(" {x} "))).map(|x| x.to_string()).collect();
    // "Go back" is a browser's own button, and "play it again" is the video's.
    let last = matches!(w[0], "open" | "reopen" | "bring" | "get") && has(&["it", "that", "this", "tab", "page", "video", "window", "site", "website"]) && !has(&["the"]);
    (if words.is_empty() { last } else { w[0] != "go" || s.starts_with("go back to ") }).then_some(words)
}

/// How well these words fit a page: two for each one in its title, one for each elsewhere on it. 0 if too few do.
pub fn fits(words: &[String], title: &str, also: &str) -> usize {
    let list = |t: &str| t.to_lowercase().split(|c: char| !c.is_alphanumeric()).map(str::to_string).collect::<Vec<_>>();
    let (t, a) = (list(title), list(also));
    let score: Vec<usize> = words.iter().map(|w| if t.iter().any(|x| same(w, x)) { 2 } else if a.contains(w) { 1 } else { 0 }).filter(|n| *n > 0).collect();
    if score.len() * 3 >= words.len() * 2 { score.iter().sum() } else { 0 }
}

/// "Show me the latest joe bartolozzi reaction video": whose videos to look up while they're still talking. Only when it's plainly a request.
pub fn newest(said: &str) -> Option<String> {
    let s = clean(said).1;
    let w: Vec<&str> = s.split(' ').collect();
    let at = w.iter().position(|w| matches!(*w, "latest" | "newest" | "recent" | "last"))?;
    let asks = ["play", "show", "watch", "find", "put", "open", "go", "get", "pull", "bring", "load"].contains(&w[0]);
    let tube = matches!(w[0], "play" | "watch") || w.iter().any(|w| matches!(*w, "video" | "videos" | "vid" | "youtube" | "reaction" | "upload" | "vlog" | "episode"));
    if !asks || !tube { return None }
    // "xqc's latest reaction" has the name in front.
    let from = w[..at].iter().rposition(|w| matches!(*w, "and" | "then" | "me" | "us" | "play" | "watch" | "find" | "get" | "up" | "put")).map_or(1, |i| i + 1);
    let x: Vec<&str> = w[from.min(at)..at].iter().chain(w[at + 1..].iter()).take_while(|w| !matches!(**w, "and" | "then" | "where" | "that")).filter(|w| !matches!(**w, "video" | "videos" | "vid" | "one" | "from" | "by" | "on" | "youtube" | "the" | "of" | "a" | "his" | "her" | "their" | "channel" | "upload" | "please" | "most" | "to")).map(|w| w.strip_suffix("'s").unwrap_or(w)).collect();
    (1..=6).contains(&x.len()).then(|| x.join(" "))
}

/// Could this be about something that was open before?
pub fn earlier(said: &str) -> bool { said.split(' ').any(|w| matches!(w, "back" | "again" | "earlier" | "before" | "closed" | "reopen" | "watching" | "last" | "previous" | "was")) }

/// Is this app, or the site in this browser, somewhere with a search of its own?
pub fn searches(app: &str, title: &str) -> bool {
    let (a, t) = (app.to_lowercase(), title.to_lowercase());
    if browser(&a) || a == "msedge" {
        return ["spotify", "amazon", "ebay", "reddit", "twitch", "netflix", "google maps", "maps.google", "github", "wikipedia", "tiktok", "instagram", "facebook", "gmail", "mail.google", "google drive", "drive.google"].iter().any(|s| t.contains(s))
    }
    ["spotify", "explorer", "finder", "steam", "discord", "whatsapp", "music", "microsoft store", "app store"].iter().any(|s| a.contains(s))
}

/// The app and address the last of these steps ends up in, if they go anywhere.
pub fn place(plan: &[Action]) -> Option<(String, String)> {
    plan.iter().rev().find_map(|a| match a {
        Action::Open { app } => Some((app.clone(), app.clone())),
        Action::Url { url } => Some(("chrome".into(), url.clone())),
        Action::Play { .. } => Some(("chrome".into(), "youtube".into())),
        _ => None,
    })
}

/// The actions for words that are complete, unmistakable commands. None means it needs thought.
pub fn parse(said: &str) -> Option<Vec<Action>> {
    let (a, rest) = steps(said);
    (rest.is_empty() && !a.is_empty()).then_some(a)
}

/// The address of a site known by name.
pub fn site(name: &str) -> Option<&'static str> {
    let n = name.to_lowercase().replace(' ', "");
    SITES.iter().find(|s| s.0.replace(' ', "") == n).map(|s| s.1)
}

/// One step on its own.
/// Everyday ways of saying things, turned into the one the rules below know.
fn other_words(s: &str) -> String {
    let s = [" a little bit more", " a little more", " a bit more", " a little bit", " a little", " some more", " more", " back up", " up again", " again"].iter().find_map(|e| s.strip_suffix(e).map(|x| if e.contains("bit") || e.contains("little") { format!("{x} a bit") } else { x.into() })).unwrap_or(s.to_string());
    let s = s.as_str();
    let is = |list: &[&str]| list.contains(&s);
    if is(&["scroll", "go down", "keep going down", "scroll down further", "keep going", "scroll further down"]) { return "scroll down".into() }
    if is(&["scroll a bit", "go down a bit"]) { return "scroll down a bit".into() }
    if is(&["go up"]) { return "scroll up".into() }
    if is(&["go up a bit"]) { return "scroll up a bit".into() }
    if is(&["close that tab", "shut this tab", "shut that tab", "shut the tab", "get rid of this tab", "get rid of that tab"]) { return "close tab".into() }
    if is(&["open another tab", "open a tab", "another tab"]) { return "new tab".into() }
    if is(&["go back a page", "go back one", "go back one page", "go to the last page", "previous page"]) { return "go back".into() }
    if is(&["pause that", "pause this", "pause youtube", "pause spotify", "unpause it", "unpause that", "carry on playing", "pause the song", "pause the film"]) { return "pause".into() }
    if is(&["play the next song", "next video", "play the next video", "next one", "skip this one", "skip this video", "skip the song", "skip to the next song", "skip to the next video"]) { return "next track".into() }
    if is(&["mute that", "mute this", "mute the video", "mute youtube", "unmute that", "unmute the video"]) { return "mute".into() }
    if is(&["take a screen shot", "screen shot", "screenshot that", "screenshot this", "take a screenshot of this"]) { return "screenshot".into() }
    if is(&["exit full screen", "make the video full screen", "make this full screen", "come out of full screen", "full screen this"]) { return "full screen".into() }
    if is(&["maximise the window", "maximize the window", "maximise this window"]) { return "maximise".into() }
    if is(&["minimise the window", "minimize the window", "minimise that"]) { return "minimise".into() }
    if is(&["zoom in a bit"]) { return "zoom in".into() }
    if is(&["zoom out a bit"]) { return "zoom out".into() }
    if is(&["save the document", "save the file", "save my work"]) { return "save".into() }
    // "Turn the music down", "make it a bit louder"
    let w: Vec<&str> = s.split(' ').filter(|w| !matches!(*w, "a" | "bit" | "the" | "it" | "that" | "this" | "volume" | "sound" | "music" | "video")).collect();
    if s.contains(' ') { match w[..] { ["turn", "up"] | ["make", "louder"] | ["up"] if s != "go up" => return "volume up".into(), ["turn", "down"] | ["make", "quieter"] => return "volume down".into(), _ => {} } }
    // "Put YouTube on" is opening it, if that's what it is.
    for (a, b) in [("put ", " on"), ("stick ", " on"), ("get ", " up"), ("bring ", " up"), ("get ", " open")] {
        if let Some(x) = s.strip_prefix(a).and_then(|x| x.strip_suffix(b)).filter(|x| !x.is_empty() && known(x)) { return format!("open {x}") }
    }
    if let Some(q) = s.strip_prefix("search ").and_then(|q| q.strip_suffix(" on youtube")) { return format!("search youtube for {}", q.strip_prefix("for ").unwrap_or(q)) }
    for (a, b) in [("microsoft word", "word"), ("microsoft excel", "excel"), ("microsoft edge", "edge"), ("u tube", "youtube"), ("you chube", "youtube"), ("you tube", "youtube"), ("geo guesser", "geoguessr"), ("geo guessr", "geoguessr"), ("geoguesser", "geoguessr"), ("my emails", "gmail"), ("my email", "gmail")] {
        if let Some(x) = s.strip_suffix(a).filter(|x| x.ends_with(' ')) { return format!("{x}{b}") }
    }
    s.into()
}

/// An app that's installed, or a site it knows.
pub fn known(x: &str) -> bool {
    SITES.iter().any(|y| y.0.replace(' ', "") == x.replace(' ', "")) || { let n = os::app_names(); os::best_match(x, &n.iter().map(String::as_str).collect::<Vec<_>>()).is_some() }
}

fn one(said: &str) -> Option<Vec<Action>> {
    let (_, s) = clean(said);
    let s = other_words(&s);
    let s = s.as_str();
    let mac = cfg!(target_os = "macos");
    if crate::marks::any() && wipes(s) { return Some(vec![Action::Unmark]) }
    match s {
        "new tab" | "open a new tab" | "open new tab" => return key("ctrl+t"),
        "close tab" | "close this tab" | "close the tab" => return key("ctrl+w"),
        "reopen tab" | "reopen that tab" | "reopen the tab" | "bring that tab back" | "undo close tab" => return key("ctrl+shift+t"),
        "next tab" => return key("ctrl+tab").map(|_| vec![Action::Key { keys: "ctrl+tab".into() }]),
        "previous tab" | "last tab" => return Some(vec![Action::Key { keys: "ctrl+shift+tab".into() }]),
        "close this" | "close window" | "close this window" | "close the window" => return Some(vec![Action::Close { id: None, window: None }]),
        "minimise" | "minimize" | "minimise this" | "minimize this" | "minimise window" => return Some(vec![Action::Window { how: "minimise".into() }]),
        "maximise" | "maximize" | "maximise this" | "maximize this" | "make this bigger" => return Some(vec![Action::Window { how: "maximise".into() }]),
        "scroll down" | "down" | "keep scrolling" => return Some(vec![Action::Scroll { by: -5 }]),
        "scroll up" => return Some(vec![Action::Scroll { by: 5 }]),
        "scroll down a bit" => return Some(vec![Action::Scroll { by: -2 }]),
        "scroll up a bit" => return Some(vec![Action::Scroll { by: 2 }]),
        "scroll to the top" | "go to the top" | "top of the page" => return key(if mac { "cmd+up" } else { "ctrl+home" }),
        "scroll to the bottom" | "go to the bottom" | "bottom of the page" => return key(if mac { "cmd+down" } else { "ctrl+end" }),
        "page down" => return key("pagedown"),
        "page up" => return key("pageup"),
        "go back" | "back" => return key(if mac { "cmd+[" } else { "alt+left" }),
        "go forward" | "forward" => return key(if mac { "cmd+]" } else { "alt+right" }),
        "refresh" | "reload" | "refresh the page" | "refresh this" | "reload the page" => return key("ctrl+r"),
        "full screen" | "go full screen" | "fullscreen" | "make it full screen" => return key(if mac { "ctrl+cmd+f" } else { "f11" }),
        "copy" | "copy that" | "copy this" => return key("ctrl+c"),
        "paste" | "paste it" | "paste that" => return key("ctrl+v"),
        "undo" | "undo that" => return key("ctrl+z"),
        "redo" | "redo that" => return key("ctrl+y"),
        "select all" | "select everything" => return key("ctrl+a"),
        "save" | "save this" | "save it" | "save that" => return key("ctrl+s"),
        "press enter" | "enter" | "hit enter" => return key("enter"),
        "press escape" | "escape" => return key("esc"),
        "zoom in" => return key("ctrl+plus"),
        "zoom out" => return key("ctrl+minus"),
        "show desktop" | "show the desktop" | "show me the desktop" if !mac => return key("win+d"),
        "take a screenshot" | "screenshot" => return key(if mac { "cmd+shift+3" } else { "win+printscreen" }),
        "play" | "pause" | "pause it" | "play it" | "pause the video" | "pause the music" | "play the video" | "play the music" | "resume" | "unpause" => return key("playpause"),
        "next song" | "skip" | "skip this" | "skip song" | "skip this song" | "next track" => return key("nexttrack"),
        "previous song" | "last song" | "previous track" => return key("previoustrack"),
        "mute" | "unmute" | "mute it" | "mute the sound" | "unmute it" => return key("mute"),
        "volume up" | "turn it up" | "turn up" | "louder" | "turn the volume up" | "turn up the volume" => return Some(vec![Action::Volume { to: None, by: 10 }]),
        "volume down" | "turn it down" | "turn down" | "quieter" | "turn the volume down" | "turn down the volume" => return Some(vec![Action::Volume { to: None, by: -10 }]),
        _ => {}
    }
    for p in ["set the volume to ", "set volume to ", "volume to ", "volume ", "turn the volume down to ", "turn the volume up to ", "turn the volume to ", "turn it down to ", "turn it up to "] {
        if let Some(n) = s.strip_prefix(p).and_then(number) { return Some(vec![Action::Volume { to: Some(n), by: 0 }]) }
    }
    // Searches
    for (p, base) in [("search youtube for ", "https://www.youtube.com/results?search_query="), ("youtube search ", "https://www.youtube.com/results?search_query="), ("search google for ", "https://www.google.com/search?q="), ("google ", "https://www.google.com/search?q="), ("search the web for ", "https://www.google.com/search?q="), ("search for ", "https://www.google.com/search?q=")] {
        if let Some(q) = s.strip_prefix(p) {
            if let Some(q) = q.strip_suffix(" on youtube") { return url(format!("https://www.youtube.com/results?search_query={}", encode(q))) }
            let q = q.strip_suffix(" on google").unwrap_or(q);
            // "Google is so annoying" isn't a search.
            if p == "google " && q.split(' ').next().is_some_and(|w| " is was are has have had just does doesn't can can't will won't keeps says said maps docs drive chrome sheets thinks and or ".contains(&format!(" {w} "))) && !SITES.iter().any(|x| x.0 == s) { return None }
            // "Google it" means something they've just mentioned or can see.
            if matches!(q.split(' ').next(), Some("it" | "this" | "that" | "him" | "her" | "them" | "these" | "those" | "your")) { return None }
            if !SITES.iter().any(|x| x.0 == s) && !q.is_empty() { return url(format!("{base}{}", encode(q))) }
        }
    }
    if let Some(a) = video(s) { return Some(vec![a]) }
    if let Some(t) = s.strip_prefix("type ").filter(|t| !t.is_empty() && !t.starts_with("of ")) {
        // As it was said, with its capitals and full stops.
        let own = said.to_lowercase().find("type ").and_then(|i| said.get(i + 5..)).map(|x| x.trim()).filter(|x| clean(x).1 == clean(t).1);
        let t = own.unwrap_or(t);
        return Some(vec![Action::Type { text: t.into(), enter: false, id: None }])
    }
    // Apps and sites
    for p in ["open up ", "open ", "launch ", "start ", "load up ", "load ", "switch to ", "go to ", "go on to ", "go onto ", "go on ", "head to ", "take me to ", "bring up ", "pull up ", "show me "] {
        let Some(x) = s.strip_prefix(p) else { continue };
        let x = x.strip_prefix("the ").or_else(|| x.strip_prefix("my ")).or_else(|| x.strip_prefix("up ")).unwrap_or(x);
        let x = x.strip_suffix(" app").or_else(|| x.strip_suffix(" website")).unwrap_or(x);
        let names = os::app_names();
        let site = site(x);
        if let Some(i) = os::best_match(x, &names.iter().map(String::as_str).collect::<Vec<_>>()) {
            if site.is_none() || names[i].to_lowercase() == x { return Some(vec![Action::Open { app: names[i].clone() }]) }
        }
        if let Some(u) = site { return url(u) }
        // A name of more than three words is more likely to be several steps run together.
        if x.split(" dot ").next().unwrap_or("").split(' ').count() > 3 { continue }
        let host = x.replace(" dot ", ".").replace(' ', "");
        if host.rsplit_once('.').is_some_and(|(a, b)| !a.is_empty() && matches!(b, "com" | "uk" | "org" | "net" | "tv" | "io" | "app" | "dev" | "ai" | "gov")) { return url(format!("https://{host}")) }
    }
    if let Some(x) = s.strip_prefix("close ").or_else(|| s.strip_prefix("quit ")) {
        let names = os::app_names();
        if let Some(i) = os::best_match(x, &names.iter().map(String::as_str).collect::<Vec<_>>()) { return Some(vec![Action::Close { id: None, window: Some(names[i].clone()) }]) }
    }
    None
}

/// "put on the newest video from X", "play X's latest video", "play X on youtube"
fn video(s: &str) -> Option<Action> {
    const NEW: [&str; 5] = ["newest", "latest", "most recent", "last", "new"];
    let s = ["put on ", "play ", "watch ", "show me ", "open ", "put "].iter().find_map(|p| s.strip_prefix(p))?;
    // "The latest X reaction" is a kind of video, not a channel called that, so it needs the AI.
    if s.split(' ').any(|w| " reaction reactions reacting reacts review reviews gameplay stream podcast episode trailer song short shorts tutorial vlog interview highlights where with about when ".contains(&format!(" {w} "))) && NEW.iter().any(|n| s.contains(n)) { return None }
    let s = s.strip_suffix(" on").unwrap_or(s);
    if let Some(q) = s.strip_suffix(" on youtube").filter(|q| !q.contains("video")) { return Some(Action::Play { channel: None, about: None, search: Some(q.into()), video: None }) }
    let s = s.strip_suffix(" on youtube").unwrap_or(s).strip_prefix("the ").unwrap_or(s);
    for n in NEW {
        for by in ["from", "by"] { for v in ["video", "youtube video", "upload"] { if let Some(c) = s.strip_prefix(&format!("{n} {v} {by} ")) { return Some(Action::Play { channel: Some(c.into()), about: None, search: None, video: None }) } } }
        for v in ["video", "youtube video", "upload"] {
            if let Some(c) = s.strip_suffix(&format!(" {n} {v}")) { return Some(Action::Play { channel: Some(c.strip_suffix("'s").unwrap_or(c).into()), about: None, search: None, video: None }) }
        }
        if let Some(c) = s.strip_prefix(&format!("{n} ")).and_then(|c| c.strip_suffix(" video")) { return Some(Action::Play { channel: Some(c.into()), about: None, search: None, video: None }) }
    }
    None
}

pub fn stop(said: &str) -> bool {
    matches!(clean(said).1.as_str(), "stop" | "stop it" | "stop that" | "cancel" | "cancel that" | "never mind" | "nevermind" | "forget it" | "scratch that" | "stop stop" | "leave it")
}

pub fn yes_no(said: &str) -> Option<bool> {
    match clean(said).1.as_str() {
        "yes" | "yeah" | "yep" | "yes do it" | "do it" | "go ahead" | "sure" | "confirm" | "send it" | "yes send it" | "yeah go on" | "go on" => Some(true),
        "no" | "nope" | "don't" | "no don't" | "no thanks" => Some(false),
        _ => None,
    }
}

const VERBS: &str = " open close draw find search look put play pause make write type click press go show send delete remove move turn set start stop scroll read summarise summarize reply create add change edit fix book order buy check copy paste save download print switch bring pull tell give explain translate rename tidy organise organize sort fill select highlight zoom skip watch message email text call remind schedule paint sketch colour color rub undo redo google launch load log sign join leave mute quit clear pick choose get take use compare calculate work plan finish carry continue follow like subscribe comment post share upload drag drop resize minimise maximise record count convert rewind unmute unpause resume refresh reload restart screenshot install uninstall rewrite shorten define spell list ";
const FOLLOW: &str = " except only just without with apart no not actually wait instead also another more bigger smaller again the other that it and but what how where when who why is are does ";

/// Words that only make sense about a computer. With a question or "in ..." in front, they settle it.
const THINGS: &str = " screen tab tabs window windows app apps browser page website desktop file files folder document email emails inbox download downloads chrome youtube google paint notepad word excel spreadsheet powerpoint spotify discord video volume wifi bluetooth cursor mouse keyboard clipboard ";
/// How people start when they're talking to each other or about something, rather than asking for it.
const TALK: &str = " i i'm i've i'd i'll we we're we've we'll you you're you've you'll he he's she she's they they're it it's that that's this these those my our your his her their the a an some yeah yes yep yup nah no nope oh ah hmm well maybe because but and did didn't do don't does doesn't have has had was were wasn't there there's if honestly actually mate dad mum bro dude guys sorry thanks to of at not every most so ";

/// A word Presto's own commands or ordinary talk use, so not a name by itself.
pub fn everyday(w: &str) -> bool { [START, VERBS, FOLLOW, THINGS, TALK].iter().any(|l| l.contains(&format!(" {w} "))) }

/// What the user is pointing at by name: "the video that says priceless", "subscriptions".
pub struct Target {
    pub words: Vec<String>,
    /// They said it's something on screen, so one word is enough to go on.
    pub sure: bool,
    /// To watch, so a channel with that name isn't what they want.
    pub watch: bool,
}

/// None if the words don't name something, or name it in a way that needs eyes or thought: "the red one", "the second one".
pub fn target(said: &str) -> Option<Target> {
    const POINT: [&str; 9] = ["click on ", "click ", "press ", "tap on ", "tap ", "select ", "hit ", "choose ", "pick "];
    const ALSO: [&str; 15] = ["go back to ", "go to ", "go on to ", "go onto ", "go on ", "switch to ", "open up ", "open ", "play ", "put on ", "watch ", "show me ", "take me to ", "bring up ", "view "];
    const FILLER: &str = " the my a an that's which says saying said called named titled labelled with in on it's thumbnail thumbnails picture title written video videos one button link tab page option menu icon channel section writing text word words about ";
    const THINGS: &str = " thumbnail video button link tab option icon channel says called titled one ";
    const EYES: &str = " first second third fourth fifth sixth last next previous other another left right top bottom middle centre center under underneath above below beside near nearest corner side he she him her his they them this that these those it here there red blue green yellow orange pink purple black white grey gray brown big small biggest smallest man woman guy girl boy person face not except all every each some any and or but if when what who where how why newest latest oldest ";
    let (_, s) = clean(said);
    let point = POINT.iter().find_map(|p| s.strip_prefix(p));
    let rest = point.or_else(|| ALSO.iter().find_map(|p| s.strip_prefix(p)))?;
    let has = |list: &str, w: &str| list.contains(&format!(" {w} "));
    let watch = ["play ", "watch ", "put on "].iter().any(|p| s.starts_with(p));
    // Words read out from the screen count exactly as they are, so "was it worth it" isn't pointing at an "it".
    const READ: [&str; 11] = [" with the text ", " with the words ", " with the word ", " with the title ", " that says ", " which says ", " saying ", " says ", " called ", " titled ", " named "];
    const WHERE: [&str; 9] = [" in the thumbnail", " on the thumbnail", " in the title", " in the picture", " in its thumbnail", " written on it", " on it", " in it", " on screen"];
    let end = WHERE.iter().find_map(|w| rest.strip_suffix(w));
    let body = end.unwrap_or(rest);
    if let Some(x) = READ.iter().find_map(|m| body.split_once(m)).or_else(|| body.split_once(" with ").filter(|_| end.is_some())).map(|x| x.1) {
        let words: Vec<String> = x.split_whitespace().map(|w| w.trim_end_matches("'s").to_string()).collect();
        return (!words.is_empty() && words.len() <= 9).then_some(Target { words, sure: true, watch });
    }
    let all: Vec<&str> = rest.split_whitespace().collect();
    if all.iter().any(|w| has(EYES, w)) { return None }
    let words: Vec<String> = all.iter().filter(|w| !has(FILLER, w)).map(|w| w.trim_end_matches("'s").to_string()).collect();
    if words.is_empty() || words.len() > 9 { return None }
    Some(Target { sure: point.is_some() || all.iter().any(|w| has(THINGS, w)), watch, words })
}

/// Near enough the same word, allowing for "video" and "videos", "ten" and "10", and a slip in hearing a long one.
pub fn same(a: &str, b: &str) -> bool {
    if a == b { return true }
    let n = |s: &str| number(s).filter(|_| !matches!(s, "half" | "full" | "max"));
    if let (Some(x), Some(y)) = (n(a), n(b)) { return x == y }
    let (s, l) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    if s.len() >= 4 && l.starts_with(s) && l.len() - s.len() <= 3 { return true }
    s.len() >= 6 && l.len() - s.len() <= 1 && slips(s, l) <= 1
}

/// How many letters would have to change to make one word into the other.
fn slips(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut last = row[0];
        row[0] = i + 1;
        for j in 0..b.len() { let up = row[j + 1]; row[j + 1] = (last + (x != b[j]) as usize).min(up + 1).min(row[j] + 1); last = up }
    }
    row[b.len()]
}

/// "Circle the search bar": how to mark it, and what.
pub fn marks(s: &str) -> Option<(&'static str, &str)> {
    const HOW: [(&str, &str); 16] = [("circle ", "circle"), ("draw a circle around ", "circle"), ("draw a circle round ", "circle"), ("put a circle around ", "circle"), ("draw a ring around ", "circle"), ("draw a box around ", "box"), ("put a box around ", "box"), ("highlight ", "box"),
        ("underline ", "underline"), ("draw a line under ", "underline"), ("point to ", "arrow"), ("point at ", "arrow"), ("draw an arrow to ", "arrow"), ("draw an arrow pointing to ", "arrow"), ("draw an arrow pointing at ", "arrow"), ("put an arrow on ", "arrow")];
    let (what, shape) = HOW.iter().find_map(|(p, h)| Some((s.strip_prefix(p)?, *h)))?;
    let what = [" on my screen", " on the screen", " on screen", " for me"].iter().find_map(|e| what.strip_suffix(e)).unwrap_or(what);
    (!what.is_empty()).then_some((shape, what))
}

/// Asks to be shown something on the screen, or for something to be drawn on it, and not for a thing to be done.
pub fn shown(said: &str) -> bool {
    const HOW: [&str; 22] = [" draw ", " circle ", " underline ", " highlight ", " arrow ", " point ", " mark ", " on my screen ", " on the screen ", " where is ", " where's ", " where are ", " where do ", " where can ", " how do ", " how can ", " how to ", " teach ", " explain ", " show me how ", " show me where ", " show me which "];
    let s = format!(" {} ", clean(said).1);
    marks(s.trim()).is_some() || HOW.iter().any(|w| s.contains(w))
}

/// Asks for the drawings on the screen to go. Only means that while there are some.
fn wipes(s: &str) -> bool {
    let verb = ["clear", "remove", "erase", "wipe", "delete", "hide", "get rid of", "rub", "take away"].iter().find_map(|v| s.strip_prefix(v));
    let what = verb.map(|r| r.trim_start().trim_end_matches(" please").trim_end_matches(" off").trim_end_matches(" out"));
    what.is_some_and(|w| matches!(w, "" | "it" | "that" | "this" | "them" | "those" | "it all" | "everything" | "the screen" | "my screen") || w.split(' ').count() <= 5 && w.split(' ').any(|w| matches!(w, "drawing" | "drawings" | "mark" | "marks" | "annotations" | "writing" | "circle" | "circles" | "arrow" | "arrows" | "scribbles" | "doodles")))
}

/// "Click settings" means the one on screen, even if there's an app with that name.
pub fn points(said: &str) -> bool { let s = clean(said).1; ["click ", "press ", "tap ", "select ", "hit ", "choose "].iter().any(|p| s.starts_with(p)) }

/// Could this be for Presto? The AI makes the real decision, from the words and the screen.
/// Only talk that is plainly between people stops here, so it never leaves the computer.
pub fn maybe(said: &str, recent: bool) -> bool {
    let (named, s) = clean(said);
    let mut words = s.split(' ').filter(|w| !w.is_empty());
    let Some(first) = words.next() else { return false };
    if named || recent { return true }
    let has = |list: &str| s.split(' ').any(|w| list.contains(&format!(" {} ", w.trim_end_matches("'s"))));
    // The words come with their punctuation, so a question shows. Whether it was asked of somebody else is for the AI to judge.
    if said.trim_end().ends_with('?') && said.split_whitespace().count() > 2 { return true }
    said.split_whitespace().count() > 1 && (!TALK.contains(&format!(" {first} ")) || has(VERBS) || has(THINGS) || has(" this that here these those it game map move level round answer guess loud quiet dark bright big small tiny slow stuck wrong broken "))
}

/// Plainly meant for the computer, so work on it can start before the user has quite finished.
/// `recent` is true for a few seconds after Presto last did something.
pub fn for_us(said: &str, recent: bool) -> bool {
    let (named, s) = clean(said);
    if s.is_empty() { return false }
    if named { return true }
    let mut words = s.split(' ');
    let first = format!(" {} ", words.next().unwrap_or(""));
    let second = words.next().unwrap_or("");
    if second.is_empty() { return false }
    // "Tell Sam I said hi" is for us; "look I told you" and "go on then" are people talking.
    let chat = ["look i", "look at you", "look you", "go on", "get out", "come on", "tell me about it", "stop it", "give me a", "leave me", "leave it", "get off", "call me", "play with", "go away", "start again", "take care", "watch out", "wait for", "pick up", "get your", "put your", "like i", "like the", "like that", "like a", "like it", "like you", "like we", "use to", "work is", "text me"];
    if chat.iter().any(|c| s.starts_with(c)) { return false }
    let has = |list: &str| s.split(' ').skip(1).any(|w| list.contains(&format!(" {w} ")));
    // Anything else about the computer is for us too, unless it sounds like people talking.
    let wish = ["i want to ", "i need to ", "i'd like to ", "is ", "does "].iter().any(|w| s.starts_with(w));
    let about_it = (wish || !TALK.contains(&first)) && !THINGS.contains(&first) && has(THINGS) && !has(" you your you're we our he she they him her ");
    VERBS.contains(&first) || about_it || (recent && FOLLOW.contains(&first))
}

/// "Show me the top post on reddit" can't be about what's on screen if no window is showing Reddit. `open` is the windows' titles.
pub fn elsewhere<'a>(said: &str, mut open: impl Iterator<Item = &'a str>) -> bool {
    const POINT: &str = " this that these those it its here them him her he she they my same another other one tab tabs window windows screen page ";
    let s = format!("{} ", clean(said).1);
    if s.split_whitespace().any(|w| POINT.contains(&format!(" {w} "))) { return false }
    let Some(site) = SITES.iter().map(|x| x.0).filter(|x| [" on ", " on the ", " to ", " onto ", " from "].iter().any(|p| s.contains(&format!("{p}{x} ")))).max_by_key(|x| x.len()) else { return false };
    !open.any(|t| t.to_lowercase().contains(site))
}

/// Could this be about something already on screen? If not, the AI needn't be told what's there.
pub fn refers(said: &str) -> bool {
    const SELF: &str = " open draw make write create start put play search note remind turn set email message ";
    const THERE: &str = " this that these those it its here there them they click press tap select tick choose pick page tab tabs button link menu scroll box field form reply screen window windows first second third last next previous top bottom left right close shut switch highlighted selected current another rest everything all every same again more less bigger smaller undo delete remove picture image paste copy rename save fill sign log one ones who whose where which guy man woman person girl boy thumbnail around arrow circle ring highlight underline label point ";
    let s = clean(said).1.replace(['.', '\''], " ");
    let mut words = s.split_whitespace();
    let first = words.next().unwrap_or("");
    // Talk that starts like a chat between people gets no picture of the screen unless it points at something.
    let first = format!(" {first} ");
    !(SELF.contains(&first) || TALK.contains(&first)) || words.any(|w| THERE.contains(&format!(" {w} ")))
}

/// Words that tie a question to the screen, the moment or what was said before.
const CONTEXT: &str = " it its this that these those he him his she her hers they them their theirs here there i my our we your mine again same other else more too also one's ones and then now today tonight tomorrow yesterday latest newest current currently live still yet next last ago since until till screen video song picture photo image page tab window app site file button link box text comment message email reply response answer post channel stream film movie show episode clip game match level round score price title name book article letter note sale dad mum mate bro going happening lyrics soundtrack check weather news time left say says thing things ";
const OPS: &str = " plus minus times divided multiplied percent % squared cubed root half quarter third double ";
const UNITS: &str = " ounce ounces gram grams kilo kilos kilogram kilograms pound pounds stone stones tonne tonnes inch inches foot feet yard yards mile miles metre metres meter meters centimetre centimetres cm millimetre millimetres mm kilometre kilometres kilometer kilometers km pint pints litre litres ml millilitres gallon gallons cup cups second seconds minute minutes hour hours day days week weeks month months year years celsius fahrenheit centigrade mph kph acre acres ";

/// Can this be answered without seeing the screen? Only when it's certain, because a wrong guess gives a bad answer and doubt only costs half a second.
pub fn general(said: &str) -> bool {
    let s = clean(said).1;
    let w: Vec<&str> = s.split(' ').collect();
    let has = |list: &str, w: &str| list.contains(&format!(" {w} "));
    let after = |heads: &[&str]| heads.iter().find_map(|h| s.strip_prefix(h));
    // Sums and conversions: nothing but numbers, units and small words, so nothing else can slip in.
    if let Some(x) = after(&["what's ", "what is ", "how much is ", "how many ", "convert ", "work out ", "calculate "]) {
        let (mut nums, mut ops, mut units) = (0, 0, 0);
        if x.split(' ').all(|w| {
            let n = w.trim_end_matches('%').parse::<f64>().is_ok() || has(" one two three four five six seven eight nine ten eleven twelve fifteen twenty thirty forty fifty sixty seventy eighty ninety hundred thousand million dozen ", w);
            nums += n as i32;
            ops += (has(OPS, w) || w.ends_with('%')) as i32;
            units += has(UNITS, w) as i32;
            n || has(OPS, w) || has(UNITS, w) || has(" a an the of in is are there to by off square and ", w)
        }) && (nums > 0 && ops > 0 || units > 1) { return true }
    }
    // Everything else: no context word anywhere, even one that `clean` trims off.
    if said.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '\'').any(|w| has(CONTEXT, w.trim_end_matches("'s"))) { return false }
    // Spellings and meanings of a single word.
    if after(&["how do you spell ", "how do you spell the word ", "spell ", "define ", "what's another word for ", "what is another word for "]).is_some_and(|x| !x.contains(' ')) { return true }
    if after(&["what does ", "what does the word "]).and_then(|x| x.strip_suffix(" mean").or_else(|| x.strip_suffix(" stand for"))).is_some_and(|x| !x.contains(' ')) { return true }
    if after(&["tell me a joke", "tell us a joke", "tell me a fact", "tell me a riddle"]).is_some() { return true }
    // Something new, made from nothing. "the" or "on" usually means something already there.
    if after(&["write me a ", "write me an ", "write a ", "write an ", "make up a "]).is_some() { return !w.iter().any(|w| has(" the on around under over above below beside in and ", w)) }
    // Facts.
    if after(&["who painted ", "who wrote ", "who invented ", "who discovered ", "who composed "]).is_some() { return true }
    if after(&["who won "]).is_some() { return w.iter().any(|w| w.len() == 4 && w.parse::<u32>().is_ok()) }
    if after(&["when did ", "when was "]).is_some() { return [" war ", " empire ", " titanic "].iter().any(|h| format!("{s} ").contains(h)) || [" invented", " built", " discovered"].iter().any(|e| s.ends_with(e)) || s.starts_with("when was the battle of ") }
    if after(&["what is the ", "what's the "]).is_some_and(|x| ["capital of ", "population of ", "currency of ", "speed of light", "speed of sound", "boiling point of "].iter().any(|p| x.starts_with(p)) && !x.contains("of the ")) { return true }
    if after(&["what is a ", "what is an ", "what's a ", "what's an "]).is_some_and(|x| !x.split(' ').any(|w| has(" good best better nice fair lot bit ", w))) { return true }
    // "the" only before things that are never on screen as the thing meant: "how long is the video".
    after(&["how far is ", "how far away is ", "how tall is ", "how high is ", "how deep is ", "how big is ", "how heavy is ", "how long is "])
        .is_some_and(|x| x.starts_with("a ") || x.starts_with("an ") || x.split(' ').any(|w| has(" moon sun earth mars everest nevis eiffel nile amazon thames pacific atlantic china ", w)))
}

/// Does this carry on from what was just said? "...except the first one", "actually, make it blue".
pub fn joins(said: &str) -> bool {
    let s = said.to_lowercase().replace([',', '.'], "");
    [" except ", " but ", " and ", " also ", " apart ", " not ", " without ", " only ", " just the ", " with ", " actually ", " no ", " wait ", " instead ", " then ", " or "].iter().any(|w| format!(" {s} ").starts_with(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instant_commands() {
        let one = |s: &str| format!("{:?}", parse(s).expect(s)[0]);
        assert!(one("Hey Presto, turn the volume down to thirty.").contains("Some(30)"));
        assert!(one("volume fifty five").contains("Some(55)"));
        assert!(one("search youtube for ali a").contains("search_query=ali+a"));
        assert!(one("search for shoes on youtube please").contains("youtube.com/results?search_query=shoes"));
        assert!(one("open you tube").contains("youtube.com"));
        assert!(one("can you close this tab").contains("+w"));
        assert!(one("go to bbc dot co dot uk").contains("https://bbc.co.uk"));
        for s in ["put on the newest video from mkbhd", "play mkbhd's latest video", "Can you put on the latest mkbhd video?"] { assert!(one(s).contains("channel: Some(\"mkbhd\")"), "{s}") }
        assert!(one("play lofi beats on youtube").contains("search: Some(\"lofi beats\")"));
        assert!(parse("draw a house").is_none());
        assert!(parse("open").is_none());
        assert!(parse("open the door").is_none());
        assert!(one("play the latest m k b h d video").contains("Some(\"mkbhd\")"));
        assert!(stop("Stop!") && !stop("stop the music from playing"));
    }

    #[test]
    fn knows_the_same_thing_in_other_words() {
        for (a, b) in [("turn the music down a bit", "volume down"), ("make it louder", "volume up"), ("scroll down a bit more", "scroll down a bit"), ("skip this one", "next track"), ("close that tab", "close tab"), ("pause that", "pause"), ("take a screen shot", "screenshot"), ("search xqc on youtube", "search youtube for xqc"), ("open u tube", "open youtube"), ("put youtube on", "open youtube")] {
            assert_eq!(format!("{:?}", one(a)), format!("{:?}", one(b)), "{a}");
            assert!(one(a).is_some(), "{a}");
        }
        for s in ["google it", "google him then", "search for your keys", "type of thing", "put the kettle on", "put your shoes on", "turn the oven down", "bring your coat up"] { assert!(one(s).is_none(), "{s}: {:?}", one(s)) }
        assert!(format!("{:?}", one("Type I'll be there at 5.")).contains("I'll be there at 5."));
    }

    #[test]
    fn knows_when_to_draw_on_the_screen() {
        assert_eq!(marks("circle the search bar"), Some(("circle", "the search bar")));
        assert_eq!(marks("draw an arrow pointing to the like button on my screen"), Some(("arrow", "the like button")));
        assert_eq!(marks("draw a house"), None);
        for s in ["clear the drawings", "get rid of the circle", "rub that out", "clear my screen", "remove it", "wipe the screen", "clear all the marks please"] { assert!(wipes(s), "{s}") }
        for s in ["clear my inbox", "remove the first video", "delete this file", "hide the taskbar", "clear up the mess in here"] { assert!(!wipes(s), "{s}") }
        for s in ["draw a circle around the search button", "write hello on my screen", "where do i click to change the font", "underline the price"] { assert!(refers(s) && maybe(s, false), "{s}") }
    }

    #[test]
    fn knows_what_to_bring_back() {
        let w = |s: &str| again(s).map(|w| w.join(" "));
        for s in ["open the xqc video back up", "open back up the xqc video", "bring back the xqc video", "reopen the xqc video", "put the xqc video back on", "go back to the xqc video", "open the xqc video i was just watching"] { assert_eq!(w(s).as_deref(), Some("xqc"), "{s}") }
        for s in ["bring that back", "open that tab back up", "reopen it"] { assert_eq!(w(s).as_deref(), Some(""), "{s}") }
        for s in ["go back", "open back up the", "open back up", "play it again", "get back", "put the volume back up", "go back to the top", "don't open that back up", "open chrome", "go back to sleep"] { assert_eq!(w(s), None, "{s}") }
        let x = ["xqc".to_string()];
        assert_eq!((fits(&x, "xQc Rage prompts his Fans - YouTube", ""), fits(&x, "Best clips - YouTube", "xQc\nSubscribe"), fits(&x, "BBC News", "")), (2, 1, 0));
        assert_eq!(cut("open the xqc video back up and turn it up"), ("open the xqc video back up".into(), "turn it up".into()));
    }

    #[test]
    fn knows_whose_videos_to_look_up() {
        for s in ["go show me the latest joe bartolozzi reaction video", "go on youtube and play the latest joe bartolozzi reaction", "play the newest reaction from joe bartolozzi on youtube and make it full screen"] {
            let n = newest(s).unwrap_or_default();
            assert!(n.contains("joe bartolozzi") && n.contains("reaction") && !n.contains("video"), "{s}: {n}")
        }
        assert_eq!(newest("show me xqc's latest reaction").as_deref(), Some("xqc reaction"));
        assert_eq!(newest("go to youtube and put on ali a's most recent video").as_deref(), Some("ali a"));
        for s in ["what's the latest news", "did you see the latest joe bartolozzi video", "open the last email", "play the latest", "open chrome"] { assert_eq!(newest(s), None, "{s}") }
    }

    #[test]
    fn knows_a_plain_question() {
        for s in ["what's fifteen percent of eighty", "what is the capital of peru", "who painted the mona lisa", "how far is the moon", "how many ounces in a kilo", "how do you spell necessary", "tell me a joke", "write a poem about autumn"] { assert!(general(s), "{s}") }
        for s in ["what does this mean", "where is this", "what's the score", "who made this video", "how much is it", "what time is it", "how long is left", "how many likes has it got", "what's the title", "write a comment saying nice one", "draw a house", "write a shopping list in notepad", "how old is he", "and the capital of spain"] { assert!(!general(s), "{s}") }
    }

    #[test]
    fn cuts_long_sentences_in_the_right_places() {
        let all = |s: &str| { let (a, rest) = steps(s); (a.iter().map(|a| format!("{a:?}")).collect::<Vec<_>>().join(" | "), rest) };
        let (a, rest) = all("go to youtube search for mrbeast full screen turn it up");
        assert!(a.contains("search_query=mrbeast\"") && a.contains("by: 10") && a.matches(" | ").count() == 2 && rest.is_empty(), "{a} / {rest}");
        let (a, rest) = all("open youtube and turn the volume down to twenty oh and search for lofi beats");
        assert!(a.contains("search_query=lofi+beats") && a.contains("Some(20)") && rest.is_empty(), "{a} / {rest}");
        let (a, rest) = all("go on twitch and search for xqc");
        assert!(a.contains("twitch.tv") && rest == "search for xqc", "{a} / {rest}");
        let (a, _) = all("new tab go to chess dot com");
        assert!(a.contains("https://chess.com"), "{a}");
        for s in ["search for how to zoom in", "search for turn down for what"] { let (a, rest) = all(s); assert!(!a.contains(" | ") && rest.is_empty(), "{s}: {a} / {rest}") }
        for s in ["google is so annoying", "google maps is broken again"] { assert!(parse(s).is_none(), "{s}") }
        assert!(searches("Spotify", "Song - Artist") && searches("chrome", "xqc - Twitch - Google Chrome") && !searches("chrome", "New Tab - Google Chrome") && !searches("claude", "music and videos"));
        assert_eq!(place(&parse("go to youtube and turn it up").unwrap()).map(|p| p.1).as_deref(), Some("https://www.youtube.com"));
    }

    #[test]
    fn leaves_a_kind_of_video_to_the_ai() {
        let (a, rest) = steps("go onto youtube and look for the latest joe bartolozzi reaction");
        assert!(a.len() == 1 && rest == "look for the latest joe bartolozzi reaction", "{a:?} {rest}");
        for s in ["play the latest joe bartolozzi reaction", "play the latest joe bartolozzi reaction video", "play the latest joe bartolozzi reaction on youtube"] { assert!(parse(s).is_none(), "{s}") }
        for s in ["don't click on it", "don't play the video that says stabbed", "wait don't open chrome"] { assert!(parse(s).is_none() && target(s).is_none(), "{s}") }
    }

    #[test]
    fn knows_what_is_being_pointed_at() {
        let w = |s: &str| target(s).map(|t| t.words.join(" "));
        assert_eq!(w("click on the video with the text stabbed in the thumbnail").as_deref(), Some("stabbed"));
        assert_eq!(w("play the video that says priceless").as_deref(), Some("priceless"));
        assert_eq!(w("click on subscriptions").as_deref(), Some("subscriptions"));
        assert_eq!(w("Can you play the video with ten minute pasta recipe in the thumbnail?").as_deref(), Some("ten minute pasta recipe"));
        assert_eq!(w("click on the video with was it worth it in the thumbnail").as_deref(), Some("was it worth it"));
        assert_eq!(w("click the video called why i'm finally getting rid of my cybertruck").as_deref(), Some("why i'm finally getting rid of my cybertruck"));
        for s in ["play the one with the guy holding the globe", "open the one he's in", "i think that's peru", "guess for me"] { assert!(refers(s), "{s}") }
        for s in ["yeah we should have pasta tonight", "i was talking to dad about running"] { assert!(!refers(s), "{s}") }
        for s in ["play the one with the red car", "click the second one", "play this", "open the one under it", "what's on my screen", "play the one where he's holding spaghetti"] { assert!(w(s).is_none(), "{s}") }
        assert!(same("ten", "10") && same("subscription", "subscriptions") && same("priceless", "pricless") && !same("history", "home") && !same("car", "cat"));
    }

    #[test]
    fn does_any_number_of_steps() {
        let go = |s: &str| { let (a, rest) = steps(s); (a.iter().map(|a| format!("{a:?}")).collect::<Vec<_>>(), rest) };
        let (a, rest) = go("open youtube and scroll down and turn it up then pause the video and go back");
        assert!(a.len() == 5 && rest.is_empty(), "{a:?} {rest}");
        // Twenty is as good as two.
        let many = ["scroll down"; 20].join(" and ");
        assert_eq!(go(&many).0.len(), 20);
        assert_eq!(go("Hey Presto, open youtube and scroll down please").0.len(), 2);
        assert!(go("don't open youtube").0.is_empty());
        // Only one page is opened, not three.
        let (a, rest) = go("open youtube and play the latest mkbhd video");
        assert!(a.len() == 1 && a[0].contains("Play") && rest.is_empty(), "{a:?} {rest}");
        // Nobody says "and" every time.
        assert_eq!(go("open youtube scroll down turn it up").0.len(), 3);
        let (a, rest) = go("open youtube and search for running form drills");
        assert!(a.len() == 1 && a[0].contains("youtube.com/results") && rest.is_empty(), "{a:?} {rest}");
        // What can be done at once is, and the AI gets the rest.
        let (a, rest) = go("open youtube and find me a video about trains and like it");
        assert!(a.len() == 1 && rest == "find me a video about trains and like it", "{a:?} {rest}");
        // Words that belong together stay together.
        for s in ["search for rock and roll", "search youtube for cats and dogs", "search for how to open a tin"] { assert_eq!(go(s).0.len(), 1, "{s}") }
        assert!(go("search for how to open a tin").0[0].contains("tin"));
        assert!(go("make a list with eggs, milk and bread").0.is_empty());
    }

    #[test]
    fn lets_the_ai_decide_about_nearly_everything() {
        for s in ["where is this", "play this", "what's the best move here", "take the horse", "i think it's peru so click there", "guess for me", "who's winning", "it's too loud", "i can't read this", "that's wrong go back", "next round", "which one should i pick", "my turn is over now you go"] { assert!(maybe(s, false), "{s}") }
        for s in ["yeah i think we should have pasta for dinner tonight", "yeah", "i was so tired yesterday", "hello"] { assert!(!maybe(s, false), "{s}") }
        assert!(maybe("blue", true));
        for s in ["Was that any good?", "Do you think he deserved it?", "Is it worth it?"] { assert!(maybe(s, false), "{s}") }
        for s in ["Yeah?", "You what?"] { assert!(!maybe(s, false), "{s}") }
    }

    #[test]
    fn knows_when_a_job_is_on_a_site_that_isnt_open() {
        let open = ["(9) Lofi beats - YouTube - Google Chrome", "Discord"];
        for s in ["show me the top post on reddit today", "find me a cheap mechanical keyboard on amazon", "Go on Twitch and look at the highest viewed streamer."] { assert!(elsewhere(s, open.into_iter()), "{s}") }
        for s in ["show me the funniest video on youtube", "share this on reddit", "find a cheap keyboard", "look for the red one on amazon"] { assert!(!elsewhere(s, open.into_iter()), "{s}") }
    }

    #[test]
    fn knows_when_the_screen_matters() {
        for s in ["draw a house", "Can you make a shopping list in Notepad with eggs, milk and bread?", "write a short note about my run"] { assert!(!refers(s), "{s}") }
        for s in ["where is this", "play this", "what's the best move", "who's winning", "close every tab except the first one", "what's on my screen", "click sign in", "write a reply to this", "put it in the box", "blue"] { assert!(refers(s), "{s}") }
    }

    #[test]
    fn knows_who_is_being_spoken_to() {
        for s in ["draw a house", "close every tab except the crazy uncle one", "can you make a shopping list", "hey presto what's the weather", "in paint draw a cat", "what's on my screen", "which tab is playing music", "keep going back in this tab until it shows the crazy uncle video", "is my wifi on", "i want to see my emails", "I need you to sort out these files", "another tab please", "full screen the video"] { assert!(for_us(s, false), "{s}") }
        for s in ["yeah i think we should have pasta for dinner tonight", "what time are you back", "look i told you already", "go on then", "stop", "no not that one", "i'll open it later", "what are you doing", "in a minute", "did you see that video", "on your left", "my laptop screen is broken", "are you watching that video", "the video was so good", "keep going mate", "is your phone on the desktop", "video games are fun", "i was on youtube all night"] { assert!(!for_us(s, false), "{s}") }
        assert!(joins("Except the crazy uncle one.") && joins("actually, make it blue") && joins("and the music") && !joins("open chrome"));
        assert!(for_us("no make it red", true));
        assert!(!for_us("yeah i think we should have pasta", true));
    }

    #[test]
    fn matches_apps_the_way_people_say_them() {
        let apps = ["Google Chrome", "Paint", "Paint 3D", "Notepad", "Notepad++", "Visual Studio Code"];
        let m = |s: &str| os::best_match(s, &apps).map(|i| apps[i]);
        assert_eq!(m("chrome"), Some("Google Chrome"));
        assert_eq!(m("note pad"), Some("Notepad"));
        assert_eq!(m("paint"), Some("Paint"));
        assert_eq!(m("door"), None);
    }
}
