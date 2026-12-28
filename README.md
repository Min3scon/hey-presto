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
| Cloudflare | Free account with no card, then paste a token | Can see pictures. About 200 to 350 requests a day (our estimate). Cloudflare says it doesn't keep what you send or train on it |
| Vercel | Free Hobby account with a payment card on file, then paste a key | Can see pictures. $5 of use a month, which is a few thousand requests (our estimate). Hey Presto tells it to use only companies that don't train on what you send. Don't buy credit, because that ends the free $5 |
| OpenRouter | Free account (18 or over), then paste a key | Can see pictures. 50 requests a day. **Google runs this free model, and may keep what you send and train on it** |
| ChatGPT | Press **Sign in**, then sign in on OpenAI's own page | Can see pictures. The first time, it gets OpenAI's official [connector](https://github.com/openai/codex) (about 100 MB to download, 310 MB on disk). [OpenAI says](https://help.openai.com/en/articles/11369540) this kind of use is included with ChatGPT plans, including Free and Go. It doesn't say how much. **OpenAI may train on what you send** until you turn off **Improve the model for everyone** in ChatGPT's settings, under **Data controls**. We haven't tested a free account yet |
| On this Mac | Press **Get 2.6 GB** | For Macs with an Apple chip. Used when the others have run out or there's no internet, and nothing you say or show leaves the Mac. It can't see pictures or draw, and it's slower. The model is Qwen 3.5 4B, made by Alibaba and [packed by Unsloth](https://huggingface.co/unsloth/Qwen3.5-4B-GGUF). [llama.cpp](https://github.com/ggml-org/llama.cpp) runs it. It needs 8 GB of disk free to start with and takes up 2.9 GB. It uses about 3 GB of memory, and gives that back after 10 minutes unused. Press **Remove** to take it off again |

Press the sliders on the bar, then **Show** beside **Add a free AI**. Press **Get a key** and Hey Presto opens the right page. Make a key there and copy it, then press **Paste key**. Hey Presto tries it straight away and keeps it in Windows Credential Manager or the Mac's Keychain. It doesn't look at what you've copied until you press **Paste key**.

For Cloudflare, sign up, then on that page:

1. Press **Use REST API**, then **Create a Workers AI API Token**, then **Create API Token**.
2. Press **Copy API Token**, then **Paste key** in Hey Presto.
3. If the row then says it still needs the account ID, copy that from the same page and press **Paste key** again.

If Vercel says it needs a card added, add one there, then switch Vercel off and on again in Hey Presto. If OpenRouter says to allow free models, do that on [its privacy page](https://openrouter.ai/settings/privacy), then the same.

A long job uses one request for each step. Cloudflare's and OpenRouter's daily allowance starts again at midnight UTC.

**[What each company's terms say](docs/free-ai.md)**, with links, and why Gemini, Groq, Mistral and others are left out. If you'd already added a Gemini or Groq key, it still works, but their terms rule out this kind of use.

**With a paid plan**

| AI | How |
|---|---|
| Claude | [Claude Code](https://code.claude.com/docs/en/setup), signed in. Pro or Max. Being signed in to the Claude app is not enough. On a Mac, press **Set up**: it installs Claude Code in a Terminal window and opens the sign-in |
| Grok | [Grok Build](https://x.ai/cli), signed in. [Grok's plans page](https://docs.grok.com/build/agents-window/models-and-pricing) says Free includes limited use. We haven't tested a free account |
| Kimi, Qwen | Their own command-line apps, signed in, with a paid plan |
| DeepSeek | A key with credit on it |

Connect more than one and Hey Presto uses them from the top down. When one reaches its limit it moves to the next by itself, and comes back later. The bar says which AI answered whenever that changes.

**To switch**, say "use ChatGPT", "switch to Cloudflare" or "use Claude again", or press **Use first** in settings. To get to Claude's or ChatGPT's own window, say "open" or "go to".

Claude is the one it's built around and tested with. It stays ready in the background, so it answers fastest. **The others are new and have only been tested with stand-ins.**

## Use it

- **Just talk.** It listens whenever its button is orange, even while it's busy, and ignores conversation that isn't meant for it. If it gets that wrong, turn on **Only answer to "Presto"** in settings.
- **Say what you want, not how.** "Show me the latest reaction video from Joe Bartolozzi" or "who's the most watched on Twitch right now?". It finds its own way around websites, and the bar shows what it's really doing.
- **Ask it things.** Ask about what's on your screen, or anything else, and it answers on the bar in a few sentences.
- **Puzzles and board games.** It works out a whole puzzle and makes all the moves in one go. In a board game, it makes its move, then waits for the other side.
- **It starts early.** With Claude, it plans while you're still talking, and does nothing until you've finished.
- **Let it show you.** "Where do I click to change the font?", "circle the search button" or "write good morning on my screen". It draws over whatever is open, and your clicks go through the drawing. Hold Esc or say "clear the drawings" to remove it.
- **Get something back.** "Open that video back up" reopens a page you closed, without an AI if it's clear which one you mean.
- **Every screen.** It understands what is on every monitor. On Windows, "play the video that says X in the thumbnail" clicks words inside pictures without any AI.
- **Change your mind.** "Actually, make it blue" or "except the first one" adds to what it's doing.
- **Stop it.** Say "stop" or press Esc.
- **Turn it off.** Press the orange button, or Ctrl+Alt+Space (Ctrl+Option+Space on a Mac).
- **The icon.** It sits by the clock on Windows, or in the menu bar on a Mac. On Windows, click it to turn listening on or off, and right-click it for settings and quit. It may be hidden behind the **^** arrow: drag it out to keep it in view. On a Mac, click it for a menu with the same choices.

It asks before it sends, posts, pays, buys or deletes. If you've just told it exactly what to send or delete, it may go ahead. One yes covers the rest of the job, but it asks again before paying, deleting something for good, running a command or giving something access. It never types passwords. It finds buttons by name, so it can miss one. Keep an eye on it with anything that matters.

Videos and other people talking nearby can still set it off.

## What leaves your computer

Speech is turned into words on your computer. No sound is ever sent anywhere.

While it's listening, it keeps a list of what's on your screen ready, on your computer only. It reads the screen again only after you've used the mouse or keyboard or changed window, and pauses while a full-screen game or film is running.

Talk that is plainly people chatting is dropped, and instant commands don't need an AI. **Anything else goes to the AI account you use, together with a picture of your screens**, even if you weren't talking to Hey Presto. The AI ignores it if it wasn't meant for Presto, but it has still been sent, and it uses your AI allowance.

With Claude, your words and screen can be sent while you're still talking. Asking for someone's latest video looks that name up on YouTube, which can also start early.

So it can bring a page back, it remembers the titles and addresses of up to 60 web pages you've had in view. They're kept in memory only, and gone when you quit. Private windows and addresses that look like they hold a password or sign-in code are left out. If you ask for something from earlier and it isn't clear which, up to ten of them go to your AI.

Nothing you say is saved. For finding faults, you can put an empty file called `log.txt` beside the app on Windows, or in **Contents/MacOS** inside the app on a Mac. It then writes down everything it hears and does there. Delete the file to stop it.

To have it ignore everything else, turn on **Only answer to "Presto"** in settings. Then only sentences starting with "Presto" are used.

Along with your words, the company gets the names of your open windows and, when it matters, the buttons and text in the front window. An AI that can't see pictures doesn't get the picture.

## Speed

Measured on a Windows 10 desktop:

| What | Time |
|---|---|
| "Open Chrome" | starts 0.2 s after you stop talking |
| "How many people live in Japan?" (Claude) | answered 1.8 to 2.4 s after you stop talking |
| A sudoku with 51 empty squares (Claude) | solved in 3.6 s |
| Its reply to a chess move (Claude) | 1.1 s on average, or 0.2 s when it had guessed the move |

The puzzle and the game were on practice pages, so a real website may be slower. Claude's times also depend on your connection and how busy it is.

While it waits it uses under 2% of one processor core and about 165 MB of memory, most of it the speech model. Claude's own helper takes about 400 MB more, and closes after ten minutes without use.

"Draw a house with a red roof and a yellow sun" gave this:

![The house it drew](assets/house.png)

## Build it

You need [Rust](https://rustup.rs). `cargo build --release`, then `packaging/windows.ps1` on Windows or `packaging/mac.sh` on a Mac. `hey-presto do "draw a house"` runs one request from a terminal.

## Licence

MIT. The speech model and libraries have their own licences: see [CREDITS](CREDITS.md).
