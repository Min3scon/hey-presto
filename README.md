# Hey Presto

Talk to your computer. It does it.

Say "open Chrome", "put on the newest video from MKBHD", "close every tab except this one" or "draw me a house". Hey Presto listens, works out what you mean, and uses your apps to get it done. It runs on the AI account you already have.

![The Hey Presto bar](assets/bar.png)

## Get it

**[Download for Windows or Mac](https://github.com/Min3scon/hey-presto/releases/latest)**

**Windows 10 or 11:** unzip it anywhere and open **Hey Presto**. Windows may say it doesn't recognise the app, because it isn't signed. Choose **More info**, then **Run anyway**.

**Mac (macOS 13 or later):** unzip it, move **Hey Presto** to Applications and open it. The first time, macOS will block it because it isn't signed by an Apple developer. Go to **System Settings → Privacy & Security** and choose **Open Anyway**. Then allow Microphone, Accessibility and Screen Recording when it asks.

**The Mac version is new.** It passes its tests on a rented Mac, but nobody has used it day to day yet. Drawings on a Mac are black outlines, and work best with Chrome as your browser.

## Connect an AI

Opening apps and websites, playing YouTube videos, volume, scrolling and tabs all work with no account. Anything that needs thinking uses an AI. Press the sliders on the bar to see which ones you have.

**Free**

| AI | How | Good to know |
|---|---|---|
| Groq | Free account, then paste a key | The free model can't see pictures, so it relies on the names of buttons |
| Gemini | Free Google account, then paste a key | Can see pictures |
| OpenRouter | Free account, then paste a key | About 50 requests a day |

Press **Paste key** and Hey Presto opens the right page. Copy your key there, then press it again.

**With a paid plan**

| AI | How |
|---|---|
| Claude | [Claude Code](https://code.claude.com/docs/en/setup), signed in. Pro or Max |
| ChatGPT | [Codex](https://developers.openai.com/codex/cli), signed in. OpenAI lists the version this uses from Plus up |
| Grok | [Grok Build](https://x.ai/cli), signed in. SuperGrok or X Premium+ |
| Kimi, Qwen | Their own command-line apps, signed in |
| DeepSeek | A key with credit on it |

Connect more than one and Hey Presto uses them from the top down. When one reaches its limit it moves to the next by itself, and comes back later.

Claude is the one it's built around and tested with. It stays ready in the background, so it answers fastest. **The others are new and have only been tested with stand-ins.**

## Use it

- **Just talk.** It listens while the bar says "Listening", and ignores conversation that isn't meant for it. If it gets that wrong, turn on **Only answer to "Presto"** in settings.
- **Change your mind.** "Actually, make it blue" or "except the first one" adds to what it's doing.
- **Stop it.** Say "stop" or press Esc.
- **Turn it off.** Press the orange button, or Ctrl+Alt+Space (Ctrl+Option+Space on a Mac).

It asks before it sends, posts, pays, buys or deletes, and it won't type into password boxes. It finds those buttons by name, so it can miss one. Keep an eye on it with anything that matters.

## What leaves your computer

Speech is turned into words on your computer. No sound is ever sent anywhere. Words that don't seem meant for it are dropped and never shown.

When you ask for something that needs an AI, that company gets your words, the names of your open windows and, when it matters, the buttons and text in the front window or a picture of the screen.

## Speed

Measured on a Windows 10 desktop, from the moment you stop talking:

| You say | Time |
|---|---|
| "Open Chrome", "scroll down", volume | 0.3 s |
| "Put on the newest video from MKBHD" | 1.4 s |
| "Draw a house with a red roof and a yellow sun" (Claude) | first line after 1.4 s, finished in 5 s |
| "How many people live in Japan?" (Claude) | 1.5 s |
| "Close every tab except this one" (Claude) | 2 to 3.5 s |

![The house it drew](assets/house.png)

Claude's times depend on your connection and how busy it is.

While it waits it uses no measurable processor time and about 135 MB of memory, nearly all of it the speech model. Claude's own helper takes about 400 MB more, and closes after ten minutes without use.

## Build it

You need [Rust](https://rustup.rs). `cargo build --release`, then `packaging/windows.ps1` on Windows or `packaging/mac.sh` on a Mac. `hey-presto do "draw a house"` runs one request from a terminal.

## Licence

MIT. The speech model and libraries have their own licences: see [CREDITS](CREDITS.md).
