//! Things that need no AI: recognised by their words and done straight away.
use crate::act::Action;
use crate::os;

/// Lower case, no punctuation, no "please". Says whether the user called Presto by name.
pub fn clean(said: &str) -> (bool, String) {
    let mut s: String = said.to_lowercase().chars().map(|c| if c.is_alphanumeric() || "'.%".contains(c) { c } else { ' ' }).collect();
    s = s.split_whitespace().map(|w| w.trim_matches('.')).filter(|w| !matches!(*w, "" | "um" | "uh" | "er" | "erm")).collect::<Vec<_>>().join(" ");
    let mut named = false;
    // Speech recognition hears "Presto" in a few ways.
    for n in ["hey presto", "hay presto", "hey pressed oh", "hey press to", "hey pressto", "a presto", "okay presto", "ok presto", "presto", "pressed oh"] {
        if let Some(r) = s.strip_prefix(n).filter(|r| r.is_empty() || r.starts_with(' ')) { named = true; s = r.trim().into(); break }
    }
    loop {
        let before = s.len();
        for p in ["please ", "can you ", "could you ", "would you ", "will you ", "okay ", "ok ", "right ", "so ", "now ", "then ", "just ", "and ", "i want you to ", "i need you to ", "i'd like you to ", "let's ", "go ahead and "] {
            if let Some(r) = s.strip_prefix(p) { s = r.into() }
        }
        for p in [" please", " for me", " now", " thanks", " thank you"] {
            if let Some(r) = s.strip_suffix(p) { s = r.into() }
        }
        if s.len() == before { return (named, s) }
    }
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

/// The actions for words that are a complete, unmistakable command. None means it needs thought.
pub fn parse(said: &str) -> Option<Vec<Action>> {
    let (_, s) = clean(said);
    let s = s.as_str();
    let mac = cfg!(target_os = "macos");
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
    if s.contains(" and then ") || s.contains(" then ") { return None }
    // Searches
    for (p, base) in [("search youtube for ", "https://www.youtube.com/results?search_query="), ("youtube search ", "https://www.youtube.com/results?search_query="), ("search google for ", "https://www.google.com/search?q="), ("google ", "https://www.google.com/search?q="), ("search the web for ", "https://www.google.com/search?q="), ("search for ", "https://www.google.com/search?q=")] {
        if let Some(q) = s.strip_prefix(p) {
            if let Some(q) = q.strip_suffix(" on youtube") { return url(format!("https://www.youtube.com/results?search_query={}", encode(q))) }
            let q = q.strip_suffix(" on google").unwrap_or(q);
            if !SITES.iter().any(|x| x.0 == s) && !q.is_empty() { return url(format!("{base}{}", encode(q))) }
        }
    }
    if let Some(a) = video(s) { return Some(vec![a]) }
    if let Some(t) = s.strip_prefix("type ").filter(|t| !t.is_empty()) { return Some(vec![Action::Type { text: t.into(), enter: false, id: None }]) }
    // Apps and sites
    for p in ["open up ", "open ", "launch ", "start ", "load up ", "load ", "switch to ", "go to ", "go on ", "bring up ", "pull up ", "show me "] {
        let Some(x) = s.strip_prefix(p) else { continue };
        let x = x.strip_prefix("the ").or_else(|| x.strip_prefix("my ")).or_else(|| x.strip_prefix("up ")).unwrap_or(x);
        let x = x.strip_suffix(" app").or_else(|| x.strip_suffix(" website")).unwrap_or(x);
        let names = os::app_names();
        let site = SITES.iter().find(|y| y.0.replace(' ', "") == x.replace(' ', ""));
        if let Some(i) = os::best_match(x, &names.iter().map(String::as_str).collect::<Vec<_>>()) {
            if site.is_none() || names[i].to_lowercase() == x { return Some(vec![Action::Open { app: names[i].clone() }]) }
        }
        if let Some((_, u)) = site { return url(*u) }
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
    let s = ["put on ", "play ", "watch ", "show me ", "open ", "put "].iter().find_map(|p| s.strip_prefix(p))?;
    let s = s.strip_suffix(" on").unwrap_or(s);
    if let Some(q) = s.strip_suffix(" on youtube").filter(|q| !q.contains("video")) { return Some(Action::Play { channel: None, search: Some(q.into()) }) }
    let s = s.strip_suffix(" on youtube").unwrap_or(s).strip_prefix("the ").unwrap_or(s);
    const NEW: [&str; 5] = ["newest", "latest", "most recent", "last", "new"];
    for n in NEW {
        for by in ["from", "by"] { for v in ["video", "youtube video", "upload"] { if let Some(c) = s.strip_prefix(&format!("{n} {v} {by} ")) { return Some(Action::Play { channel: Some(c.into()), search: None }) } } }
        for v in ["video", "youtube video", "upload"] {
            if let Some(c) = s.strip_suffix(&format!(" {n} {v}")) { return Some(Action::Play { channel: Some(c.strip_suffix("'s").unwrap_or(c).into()), search: None }) }
        }
        if let Some(c) = s.strip_prefix(&format!("{n} ")).and_then(|c| c.strip_suffix(" video")) { return Some(Action::Play { channel: Some(c.into()), search: None }) }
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

/// Is this meant for the computer? Decided here, so other talk never leaves it.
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

/// Could this be about something already on screen? If not, the AI needn't be told what's there.
pub fn refers(said: &str) -> bool {
    const SELF: &str = " open draw make write create start put play what how who when where why tell find look search show note remind turn set email message ";
    const THERE: &str = " this that these those it its here there them they click press tap select tick choose pick page tab tabs button link menu scroll box field form reply screen window windows first second third last next previous top bottom left right close shut switch highlighted selected current another rest everything all every same again more less bigger smaller undo delete remove picture image video paste copy rename save fill sign log ";
    let s = clean(said).1.replace(['.', '\''], " ");
    let mut words = s.split_whitespace();
    let first = words.next().unwrap_or("");
    !SELF.contains(&format!(" {first} ")) || words.any(|w| THERE.contains(&format!(" {w} ")))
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
        assert!(stop("Stop!") && !stop("stop the music from playing"));
    }

    #[test]
    fn knows_when_the_screen_matters() {
        for s in ["draw a house", "Can you make a shopping list in Notepad with eggs, milk and bread?", "hey presto how many people live in japan", "write a short note about my run"] { assert!(!refers(s), "{s}") }
        for s in ["close every tab except the first one", "what's on my screen", "click sign in", "write a reply to this", "put it in the box", "blue"] { assert!(refers(s), "{s}") }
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
