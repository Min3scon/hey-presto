# Hey Presto

Talk to your computer. It does it.

Say "open Chrome", "put on the newest video from MKBHD", "close every tab except this one" or "draw me a house". Hey Presto listens, works out what you mean, and uses your apps to get it done. You can ask for any number of things in one sentence. It runs on the AI account you already have.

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
| Cloudflare | Free account with no card, then paste a token | Can see pictures. About 200 to 350 requests a day (our estimate). Cloudflare says it doesn't train on what you send |
| OpenRouter | Free account, then paste a key | Can see pictures. 50 requests a day. The company running the model may keep what you send |
| ChatGPT | Press **Sign in**, then sign in on OpenAI's own page | Can see pictures. The first time, it gets OpenAI's official [connector](https://github.com/openai/codex) (about 100 MB to download, 310 MB on disk). [OpenAI says](https://help.openai.com/en/articles/11369540) this kind of use is included with ChatGPT plans, including Free and Go. It doesn't say how much. We haven't tested a free account yet |
| On this Mac | Press **Get 2.6 GB** | For Macs with an Apple chip. Used when the others have run out or there's no internet, and nothing you say or show leaves the Mac. It can't see pictures or draw, and it's slower. The model is Qwen 3.5 4B, made by Alibaba and [packed by Unsloth](https://huggingface.co/unsloth/Qwen3.5-4B-GGUF). [llama.cpp](https://github.com/ggml-org/llama.cpp) runs it. It needs 8 GB of disk free to start with and takes up 2.9 GB. It uses about 3 GB of memory, and gives that back after 10 minutes unused. Press **Remove** to take it off again |

Press **Paste key** and Hey Presto opens the right page. Copy your key there, then press it again.

For Cloudflare, sign up, then on that page:

1. Press **Use REST API**, then **Create a Workers AI API Token**, then **Create API Token**.
2. Press **Copy API Token**, then **Paste key** in Hey Presto.
3. If the row then says it still needs the account ID, copy that from the same page and press **Paste key** again.

A long job uses one request for each step. The daily allowance starts again at midnight UTC. Groq and Gemini are no longer offered, because their terms rule out personal use or free use in the UK. If you'd already added a key for one, it still works.

**With a paid plan**

| AI | How |
|---|---|
| Claude | [Claude Code](https://code.claude.com/docs/en/setup), signed in. Pro or Max |
| Grok | [Grok Build](https://x.ai/cli), signed in. [Grok's plans page](https://docs.grok.com/build/agents-window/models-and-pricing) says Free includes limited use. We haven't tested a free account |
| Kimi, Qwen | Their own command-line apps, signed in |
| DeepSeek | A key with credit on it |

Connect more than one and Hey Presto uses them from the top down. When one reaches its limit it moves to the next by itself, and comes back later.

Claude is the one it's built around and tested with. It stays ready in the background, so it answers fastest. **The others are new and have only been tested with stand-ins.**

## Use it

- **Just talk.** It listens while the bar says "Listening", and ignores conversation that isn't meant for it. If it gets that wrong, turn on **Only answer to "Presto"** in settings.
- **Say what you want, not how.** "Show me the latest reaction video from Joe Bartolozzi" or "who's the most watched on Twitch right now?". It finds its own way around websites, and shows what it's doing on the bar.
- **Let it show you.** "Where do I click to change the font?", "circle the search button" or "write good morning on my screen". It draws over whatever is open, and your clicks go through the drawing. Hold Esc or say "clear the drawings" to remove it.
- **Get something back.** "Open that video back up" reopens a page you closed, without an AI if it's clear which one you mean.
- **Every screen.** It understands what is on every monitor. On Windows, "play the video that says X in the thumbnail" clicks words inside pictures without any AI.
- **Change your mind.** "Actually, make it blue" or "except the first one" adds to what it's doing.
- **Stop it.** Say "stop" or press Esc.
- **Turn it off.** Press the orange button, or Ctrl+Alt+Space (Ctrl+Option+Space on a Mac).
- **The icon.** It sits by the clock on Windows, or in the menu bar on a Mac. On Windows, click it to turn listening on or off, and right-click it for settings and quit. It may be hidden behind the **^** arrow: drag it out to keep it in view. On a Mac, click it for a menu with the same choices.

It asks before it sends, posts, pays, buys or deletes, and it never types passwords. It finds those buttons by name, so it can miss one. Keep an eye on it with anything that matters.

## What leaves your computer

Speech is turned into words on your computer. No sound is ever sent anywhere.

While it's listening, it keeps a list of what's on your screen ready, on your computer only. It reads the screen again only after you've used the mouse or keyboard or changed window, and pauses while a full-screen game or film is running.

Talk that is plainly people chatting is dropped, and instant commands don't need an AI. **Anything else goes to the AI account you use, together with a picture of your screens**, even if you weren't talking to Hey Presto. The AI ignores it if it wasn't meant for Presto, but it has still been sent, and it uses your AI allowance.

Asking for someone's latest video looks that name up on YouTube. It can start while you're still talking.

So it can bring a page back, it remembers the titles and addresses of up to 60 web pages you've had in view. They're kept in memory only, and gone when you quit. Private windows and addresses that look like they hold a password or sign-in code are left out. If you ask for something from earlier and it isn't clear which, up to ten of them go to your AI.

Nothing you say is saved. If you put an empty file called `log.txt` beside the app, it writes down everything it hears and does there, for finding faults. Delete the file to stop it.

To have it ignore everything else, turn on **Only answer to "Presto"** in settings. Then only sentences starting with "Presto" are used.

Along with your words, the company gets the names of your open windows and, when it matters, the buttons and text in the front window. An AI that can't see pictures doesn't get the picture.

## Speed

Measured on a Windows 10 desktop, from the moment you stop talking:

| You say | Time |
|---|---|
| "Open Chrome", "scroll down", volume | 0.3 s TODO-MEASURE |
| "Put on the newest video from MKBHD" | 1.4 s TODO-MEASURE |
| "Draw a house with a red roof and a yellow sun" (Claude) | first line after 1.4 s TODO-MEASURE, finished in 5 s TODO-MEASURE |
| "How many people live in Japan?" (Claude) | 1.5 s TODO-MEASURE |
| "Close every tab except this one" (Claude) | 2 to 3.5 s TODO-MEASURE |

![The house it drew](assets/house.png)

Claude's times depend on your connection and how busy it is.

While it waits it uses no measurable processor time TODO-MEASURE and about 135 MB TODO-MEASURE of memory, nearly all of it the speech model. Claude's own helper takes about 400 MB TODO-MEASURE more, and closes after ten minutes without use.

## Build it

You need [Rust](https://rustup.rs). `cargo build --release`, then `packaging/windows.ps1` on Windows or `packaging/mac.sh` on a Mac. `hey-presto do "draw a house"` runs one request from a terminal.

## Licence

MIT. The speech model and libraries have their own licences: see [CREDITS](CREDITS.md).
