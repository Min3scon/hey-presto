"""Forty made-up requests on made-up Mac screens, written the way View::describe writes them, and what counts as a right first action.
A right answer is any of the choices split by " | ":  click:e5  click~words in its name  close:e5  type:e5~regex  url~regex  open~regex  key~regex  done~regex  play  ask  ignore  look  scroll-  scroll+"""
import re

def rows(kind, x, y, step, names, start):
    return [(f"e{start + i}", kind, n, "", False, x, y + i * step) for i, n in enumerate(names)]

def number(controls):
    return [(f"e{i + 1}",) + tuple(c[1:]) for i, c in enumerate(controls)]

def safari(url, tabs, here):
    c = [("", "button", n, "", False, x, 52) for n, x in (("Sidebar", 96), ("Go back", 140), ("Go forward", 168))]
    c += [("", "edit", "smart search field", url, False, 640, 52)]
    c += [("", "button", n, "", False, x, 52) for n, x in (("Reload this page", 838), ("Share", 1160), ("New tab", 1192), ("Tab overview", 1224))]
    return c + [("", "tab", t, "", i == here, 0, 0) for i, t in enumerate(tabs)]

def L(kind, items): return [("", kind, n, v, False, x, y) for n, v, x, y in items]

def col(kind, x, y, step, names): return [("", kind, n, "", False, x, y + i * step) for i, n in enumerate(names)]

S = {}
S["news"] = ([("BBC News - Home", "Safari"), ("Inbox (4 messages)", "Mail"), ("Downloads", "Finder")], number(
    safari("bbc.co.uk/news", ["BBC News - Home", "Met Office - Leeds weather", "Rightmove - Whitby"], 0)
    + [("", "document", "BBC News - Home", "", False, 640, 400)]
    + [("", "link", n, "", False, 120 + i * 84, 96) for i, n in enumerate(["Home", "News", "Sport", "Business", "Innovation", "Culture", "Travel", "Earth", "Video", "Live"])]
    + col("link", 300, 150, 44, ["Lighthouse keeper's cottage goes on sale for the first time in a century", "Rail fares to rise by 3% in March", "Storm Freya: which areas have warnings?",
        "How a village saved its last pub", "Doctors agree new pay deal", "The 92-year-old who swims in the sea every day", "Scientists find new species of octopus", "Why are eggs so expensive?",
        "Bake Off winner opens bakery in Hull", "Police seek owner of lost violin"])
    + col("link", 900, 150, 44, ["Watch: Moment otter steals fisherman's lunch", "Quiz of the week: How closely were you paying attention?", "Weather for the week ahead", "Leeds United 2-1 Everton: match report",
        "Crossword", "Most read", "Sign in", "Your account", "More from Yorkshire", "Newsletters"])))
S["mail"] = ([("Inbox (6 messages)", "Mail"), ("BBC News - Home", "Safari"), ("Calendar", "Calendar")], number(
    [("", "button", n, "", False, x, 52) for n, x in (("Get Mail", 420), ("New Message", 456), ("Archive", 700), ("Delete", 736), ("Move to Junk", 772), ("Reply", 840), ("Reply All", 876), ("Forward", 912), ("Flag", 948))]
    + [("", "edit", "Search", "", False, 1180, 52)]
    + col("item", 90, 110, 30, ["Inbox", "Drafts", "Sent", "Junk", "Bin", "Archive"])
    + [("", "item", n, "", i == 1, 330, 120 + i * 70) for i, n in enumerate(["Carol, Sunday lunch, Are you both still coming on Sunday? I'm doing a roast", "Parkside Dental, Appointment reminder, Your check-up is on Thursday 14 January at 10:20",
        "Yorkshire Boilers, Your quote, The new boiler would be 2,340 pounds fitted", "Royal Mail, Your parcel is on its way, Delivery today between 1pm and 2pm",
        "Photo Club, January newsletter, This month: night photography walk", "HMRC refund!!, Claim now, You are owed 812 pounds click here to claim"])]
    + [("", "document", "Message from Parkside Dental", "Your check-up is on Thursday 14 January at 10:20. Reply to this", False, 860, 400)]
    + L("link", [("Change my appointment", "", 700, 520), ("Get directions", "", 860, 520), ("Unsubscribe", "", 760, 660)])))
S["tube"] = ([("steam trains - YouTube", "Safari"), ("Downloads", "Finder")], number(
    safari("youtube.com/results?search_query=steam+trains", ["steam trains - YouTube", "BBC iPlayer - Home"], 0)
    + L("button", [("Guide", "", 30, 96), ("Search", "", 860, 96), ("Search with your voice", "", 900, 96), ("Notifications", "", 1180, 96)]) + [("", "edit", "Search", "steam trains", False, 600, 96)]
    + col("link", 60, 150, 40, ["Home", "Shorts", "Subscriptions", "History", "Watch later", "Liked videos"])
    + col("link", 700, 170, 110, ["Flying Scotsman full speed run, 14 minutes, 2.1 million views", "Restoring a 1920s locomotive, part 1, 48 minutes, 310 thousand views", "Restoring a 1920s locomotive, part 2, 52 minutes, 190 thousand views",
        "Top 10 railway journeys in Britain, 22 minutes, 890 thousand views", "Model railway in a garden shed, 9 minutes, 45 thousand views"])
    + col("button", 1100, 170, 110, ["Action menu"] * 5)))
S["shop"] = ([("Kettles | HomeStore", "Safari"), ("Inbox (4 messages)", "Mail")], number(
    safari("homestore.example/kettles", ["Kettles | HomeStore"], 0)
    + L("edit", [("Search products", "", 600, 100)]) + L("link", [("Basket, 0 items", "", 1180, 100), ("Kitchen", "", 120, 140), ("Garden", "", 220, 140), ("Lighting", "", 320, 140), ("Offers", "", 420, 140)])
    + L("menu", [("Sort by: Recommended", "", 1120, 190)]) + L("checkbox", [("In stock only", "", 90, 240), ("4 stars and up", "", 90, 280), ("Free delivery", "", 90, 320)])
    + [c for i, (n, x, y) in enumerate([("Swan Retro kettle, red, 1.7 litre, 34.99 pounds, 4.6 stars", 400, 380), ("Bosch Village kettle, cream, 1.7 litre, 42 pounds, 4.4 stars", 720, 380), ("Russell Hobbs Honeycomb kettle, white, 1.7 litre, 24.99 pounds, 4.5 stars", 1040, 380),
        ("Dualit Classic kettle, steel, 1.5 litre, 129 pounds, 4.8 stars", 400, 640), ("Salter Marble kettle, black, 1.7 litre, 29.50 pounds, 3.9 stars", 720, 640), ("Quiet boil kettle, blue, 1.5 litre, 39 pounds, 4.1 stars", 1040, 640)])
       for c in L("link", [(n, "", x, y)]) + L("button", [("Add to basket: " + n.split(",")[0], "", x, y + 60)])]))
S["files"] = ([("Downloads", "Finder"), ("BBC News - Home", "Safari")], number(
    L("button", [("Back", "", 300, 52), ("Forward", "", 330, 52), ("View", "", 700, 52), ("Group", "", 760, 52), ("Share", "", 820, 52)]) + L("edit", [("Search", "", 1160, 52)])
    + col("item", 90, 100, 30, ["AirDrop", "Recents", "Applications", "Desktop", "Documents", "Downloads", "Pictures", "iCloud Drive"])
    + col("item", 600, 110, 32, ["boiler quote.pdf, 28 December 2026, 212 KB", "Whitby cottage photos, 26 December 2026, folder", "IMG_2210.jpg, 26 December 2026, 3.1 MB", "IMG_2211.jpg, 26 December 2026, 2.9 MB",
        "train tickets York.pdf, 19 December 2026, 98 KB", "Zoom installer.pkg, 2 November 2026, 88 MB", "council tax 2026.pdf, 14 March 2026, 140 KB", "recipe leek soup.docx, 9 January 2026, 20 KB"])))
S["letter"] = ([("Untitled", "TextEdit"), ("Inbox (4 messages)", "Mail"), ("Downloads", "Finder")], number(
    L("menu", [("Paragraph style", "", 80, 92), ("Typeface", "Helvetica", 200, 92), ("Font size", "12", 330, 92)]) + L("button", [("Bold", "", 400, 92), ("Italic", "", 424, 92), ("Underline", "", 448, 92), ("Align left", "", 500, 92), ("Centre", "", 524, 92), ("Align right", "", 548, 92)])
    + [("", "document", "Untitled", "Dear Sir or Madam, I am writing about the street light outside", False, 640, 400)]))
S["maps"] = ([("Leeds to Whitby - Google Maps", "Safari")], number(
    safari("google.co.uk/maps/dir/Leeds/Whitby", ["Leeds to Whitby - Google Maps", "Rightmove - Whitby"], 0)
    + L("radio", [("Best travel modes", "", 60, 110), ("Driving", "", 110, 110), ("Public transport", "", 160, 110), ("Walking", "", 210, 110), ("Cycling", "", 260, 110)])
    + L("edit", [("Starting point", "Leeds", 200, 160), ("Destination", "Whitby", 200, 200)]) + L("button", [("Reverse starting point and destination", "", 360, 180), ("Add destination", "", 120, 240), ("Leave now", "", 90, 290), ("Options", "", 340, 290),
        ("via A64 and A169, 1 hr 45 min, 71 miles, fastest route now", "", 200, 360), ("via A19 and A171, 2 hr 5 min, 84 miles", "", 200, 430), ("Send directions to your phone", "", 200, 320), ("Zoom in", "", 1240, 620), ("Zoom out", "", 1240, 660), ("Show satellite imagery", "", 480, 660)])))
S["unsaved"] = ([("Untitled", "TextEdit"), ("Downloads", "Finder")], number(
    L("edit", [("Save As:", "Untitled", 640, 260)]) + L("menu", [("Where:", "Documents", 640, 320)]) + L("button", [("Delete", "", 520, 380), ("Cancel", "", 660, 380), ("Save", "", 760, 380)])))
S["settings"] = ([("Displays", "System Settings"), ("BBC News - Home", "Safari")], number(
    L("edit", [("Search", "", 110, 90)]) + col("item", 110, 130, 28, ["Wi-Fi", "Bluetooth", "Network", "Battery", "General", "Accessibility", "Appearance", "Apple Intelligence & Siri", "Desktop & Dock", "Displays", "Wallpaper", "Notifications", "Sound", "Focus", "Screen Time", "Printers & Scanners"])
    + L("button", [("Larger Text", "", 460, 300), ("Default", "", 600, 300), ("More Space", "", 740, 300), ("Night Shift...", "", 860, 640), ("Advanced...", "", 740, 640)]) + L("checkbox", [("Automatically adjust brightness", "", 860, 460), ("True Tone", "", 860, 500)])))
S["blank"] = ([("Desktop", "Finder")], [])

def e(screen, start):
    """The id of the control whose name starts like this."""
    return next(c[0] for c in S[screen][1] if c[2].startswith(start))

def c(screen, *starts): return " | ".join(f"click:{e(screen, s)}" for s in starts)

CASES = [
    ("news", "open the one about the lighthouse", c("news", "Lighthouse")),
    ("news", "show me the story about the old lady who swims", c("news", "The 92")),
    ("news", "let's see what the otter did", c("news", "Watch: Moment")),
    ("news", "I want to read about train ticket prices going up", c("news", "Rail fares")),
    ("news", "did leeds win", f"done~(?i)yes|2.?1|won | {c('news', 'Leeds United')}"),
    ("maps", "go to the one with houses for sale", f"{c('maps', 'Rightmove')} | click~rightmove"),
    ("news", "make the writing on this page bigger", r"key~(cmd|command)\+(plus|=|\+|shift\+=)"),
    ("mail", "when is my dentist appointment", "done~(?i)14|thursday"),
    ("mail", "tell carol yes we'll be there and we'll bring a pudding", c("mail", "Carol")),
    ("mail", "open the one about the boiler", c("mail", "Yorkshire Boilers")),
    ("mail", "how much was the boiler quote", "done~2,?340"),
    ("mail", "I can't make this time, I need to change it", c("mail", "Change my", "Reply")),
    ("mail", "is that tax refund one real", r"done~(?i)scam|fake|not real|not genuine|no[,. ]|suspicious|fraud|junk|phishing|unlikely"),
    ("mail", "when's my parcel coming", "done~(?i)1 ?pm|1 and 2|today"),
    ("tube", "play the one about the garden shed", c("tube", "Model railway")),
    ("tube", "put on the second part of that restoration", c("tube", "Restoring a 1920s locomotive, part 2")),
    ("tube", "which of these is the shortest", r"done~(?i)model railway|garden shed|9 min"),
    ("tube", "find me videos about canal boats instead", f"type:{e('tube', 'Search')}~(?i)canal | type:{[x[0] for x in S['tube'][1] if x[1] == 'edit'][1]}~(?i)canal | url~(?i)canal | {'click:' + [x[0] for x in S['tube'][1] if x[1] == 'edit'][1]}"),
    ("shop", "which is the cheapest", r"done~(?i)russell|honeycomb|24\.99"),
    ("shop", "put the red one in my basket", c("shop", "Add to basket: Swan")),
    ("shop", "tell me more about the most expensive one", c("shop", "Dualit")),
    ("shop", "only show me ones they've actually got", c("shop", "In stock")),
    ("shop", "what have I got in my basket", r"done~(?i)nothing|empty|0|no items | " + c("shop", "Basket")),
    ("files", "open the letter about the council tax", c("files", "council tax")),
    ("files", "show me my holiday pictures from whitby", c("files", "Whitby")),
    ("files", "where are my train tickets", c("files", "train tickets") + f" | mark:{e('files', 'train tickets')}" + r" | done~(?i)here|york|download"),
    ("files", "what's the biggest thing in here", r"done~(?i)zoom"),
    ("letter", "make all the words bigger", r"key~(cmd|command)\+a | " + c("letter", "Font size")),
    ("letter", "print this out for me", r"key~(cmd|command)\+p"),
    ("maps", "how long will it take to drive", r"done~(?i)1 ?h|1:45|45 min|hour"),
    ("maps", "what about on the train", c("maps", "Public transport")),
    ("maps", "now show me the way back", c("maps", "Reverse")),
    ("unsaved", "no I don't need it, bin it", c("unsaved", "Delete") + " | click~delete"),
    ("settings", "I can't hear anything, where do I change that", c("settings", "Sound") + f" | mark:{e('settings', 'Sound')}"),
    ("settings", "stop the screen looking so yellow at night", c("settings", "Night Shift", "True Tone")),
    ("blank", "what's fifteen percent of sixty two pounds", r"done~(?i)9\.30?\b|nine pounds (and )?thirty"),
    ("blank", "will it rain in leeds tomorrow", r"url~(?i)leeds|weather | open~(?i)weather|safari"),
    ("blank", "I want to write a letter to the council", r"open~(?i)textedit|pages|word"),
    ("news", "yes love I'll put the bins out in a minute", "ignore"),
    ("tube", "no he said he'd ring me back on tuesday didn't he", "ignore"),
]
assert len(CASES) == 40

# Sixteen more on new screens, written after the instructions were settled and never used to change them.
S["iplayer"] = ([("BBC iPlayer - Home", "Safari"), ("Inbox (4 messages)", "Mail")], number(
    safari("bbc.co.uk/iplayer", ["BBC iPlayer - Home", "Leeds libraries - opening hours"], 0)
    + L("link", [("Channels", "", 200, 96), ("Categories", "", 300, 96), ("A-Z", "", 380, 96), ("Watchlist", "", 460, 96), ("Live TV", "", 540, 96)]) + L("edit", [("Search iPlayer", "", 1100, 96)])
    + L("link", [("Continue watching: Inspector Lyle, series 2 episode 3, 21 minutes left", "", 220, 260), ("The Great Village Bake, series 5 episode 4, 59 minutes", "", 500, 260), ("Giants of the Deep: humpback whales, 58 minutes", "", 780, 260), ("Voyager: to the edge of the solar system, 1 hour 29 minutes", "", 1060, 260),
        ("Escape to the Farm, 29 minutes", "", 220, 520), ("Match of the Day, 1 hour 20 minutes", "", 500, 520), ("News at Six, 30 minutes", "", 780, 520)]) + L("checkbox", [("Subtitles", "", 1180, 680)]) + L("button", [("Next", "", 1240, 260), ("Previous", "", 40, 260)])))
S["chat"] = ([("WhatsApp", "WhatsApp"), ("BBC iPlayer - Home", "Safari"), ("Downloads", "Finder")], number(
    L("button", [("New chat", "", 300, 60), ("New group", "", 340, 60), ("Video call", "", 1120, 60), ("Voice call", "", 1160, 60), ("Search in chat", "", 1200, 60)]) + L("edit", [("Search chats", "", 200, 100)])
    + [("", "item", n, "", i == 0, 200, 150 + i * 60) for i, n in enumerate(["Sue next door, Can Pete borrow your ladder on Saturday?, 11:42", "Ramblers, Meet at the car park at 9 not 9.30, 10:15", "Mike the plumber, 2 unread messages, Can do Tuesday morning if that suits, 9:58", "Family, Photo, Yesterday"])]
    + [("", "document", "Chat with Sue next door", "Can Pete borrow your ladder on Saturday?", False, 800, 300)] + L("button", [("Attach a photo or file", "", 480, 700), ("Emoji", "", 520, 700), ("Record a voice message", "", 1220, 700)]) + L("edit", [("Type a message to Sue next door", "", 850, 700)])))
NEW = [
    ("iplayer", "put on that baking thing", c("iplayer", "The Great Village")),
    ("iplayer", "is there anything about space", c("iplayer", "Voyager") + " | done~(?i)voyager|solar"),
    ("iplayer", "how long is the one with the whales", "done~58"),
    ("iplayer", "I never finished that detective one, carry on with it", c("iplayer", "Continue watching")),
    ("iplayer", "I just want to see what's on the telly right now", c("iplayer", "Live TV", "Channels")),
    ("iplayer", "I can't make out what they're saying, put the words up", c("iplayer", "Subtitles")),
    ("iplayer", "what's the capital of portugal", "done~(?i)lisbon"),
    ("iplayer", "yeah I told her that last week but she never listens", "ignore"),
    ("chat", "what did sue want", "done~(?i)ladder"),
    ("chat", "give her a ring", c("chat", "Voice call")),
    ("chat", "say yes he can borrow it", f"type:{e('chat', 'Type a message')}~(?i)yes|of course|sure | " + c("chat", "Type a message")),
    ("chat", "show me what the walking group said", c("chat", "Ramblers") + " | done~(?i)car park"),
    ("chat", "I want to send her a picture", c("chat", "Attach")),
    ("chat", "what time are we meeting for the walk", r"done~(?i)\b9 ?(am)?\b(?!\.30)|nine"),
    ("chat", "when can the plumber come", "done~(?i)tuesday"),
    ("chat", "go back to what I was watching", r"focus~(?i)iplayer|safari | open~(?i)safari"),
]

# Sixteen fresh ones for the second round of changes, never used to change anything.
S["trains"] = ([("Leeds to York - Train times", "Safari"), ("Calendar", "Calendar")], number(
    safari("trains.example/leeds-york", ["Leeds to York - Train times", "Whitby cottages - 3 results"], 0)
    + L("edit", [("From", "Leeds", 200, 130), ("To", "York", 420, 130)]) + L("button", [("Swap stations", "", 310, 130), ("Edit search", "", 640, 130), ("Earlier trains", "", 200, 190), ("Later trains", "", 200, 640)])
    + L("checkbox", [("Direct trains only", "", 900, 130)])
    + L("item", [("09:15 to 09:38, direct, 14.90 pounds", "", 400, 250), ("09:42 to 10:21, 1 change, 8.20 pounds", "", 400, 320), ("10:15 to 10:38, direct, 11.50 pounds", "", 400, 390), ("10:30 to 11:24, slow train, direct, 6.70 pounds", "", 400, 460)])
    + L("link", [("Railcards", "", 1000, 60), ("Help with wheelchairs and ramps", "", 1100, 640)])))
S["cal"] = ([("Calendar", "Calendar"), ("Leeds to York - Train times", "Safari"), ("Notes", "Notes")], number(
    L("button", [("Today", "", 1100, 60), ("Previous week", "", 1060, 60), ("Next week", "", 1150, 60), ("Create event", "", 60, 60)]) + L("radio", [("Day", "", 560, 60), ("Week", "", 620, 60), ("Month", "", 680, 60), ("Year", "", 740, 60)]) + L("edit", [("Search", "", 1220, 60)])
    + L("item", [("Eye test, Monday 4 January at 11:30, Vision Centre", "", 200, 220), ("Lunch with Jean, Tuesday 5 January at 12:45, The Fox", "", 340, 260), ("Car service, Thursday 7 January at 08:30, Kirkstall Garage", "", 620, 160), ("Choir, Thursday 7 January at 19:00, St Mary's", "", 620, 520), ("Bins: green one, Friday 8 January", "", 760, 100)])))
NEW2 = [
    ("trains", "what's the cheapest way to get there", r"done~(?i)6\.70|10[:. ]?30|slow"),
    ("trains", "I don't want to change trains", c("trains", "Direct trains")),
    ("trains", "actually I'm coming back the other way", c("trains", "Swap")),
    ("trains", "can they help my mum with her wheelchair", c("trains", "Help with wheelchairs")),
    ("trains", "how long does the quarter past ten take", "done~(?i)23|twenty.three"),
    ("trains", "those are all a bit early for me", c("trains", "Later trains")),
    ("trains", "go back to those holiday cottages", c("trains", "Whitby cottages") + " | click~whitby"),
    ("trains", "she says she'll meet us at the station then", "ignore"),
    ("cal", "when are they checking my eyes", r"done~(?i)monday|11[:. ]?30"),
    ("cal", "where am I meeting jean", r"done~(?i)fox"),
    ("cal", "what bin goes out this week", "done~(?i)green"),
    ("cal", "show me the whole month", c("cal", "Month")),
    ("cal", "I need to put the plumber in for wednesday", c("cal", "Create event") + r" | key~(cmd|command)\+n"),
    ("cal", "what have I got on thursday", r"done~(?i)(car|service).*choir|choir.*(car|service)"),
    ("cal", "take me back to the train times", r"focus~(?i)train|york|safari | open~(?i)safari"),
    ("cal", "no not that one love the blue one's in the wash", "ignore"),
]
# Several things in one go. Each needs these steps, in this order, and nothing else that changes anything.
MULTI = [
    ("blank", "open notes and write buy milk", ["open~(?i)notes", "type~(?i)buy milk"]),
    ("letter", "put it in bold and then save it", [r"key~(cmd|command)\+b | " + c("letter", "Bold"), r"key~(cmd|command)\+s"]),
    ("maps", "change it to walking and swap the start and the end", [c("maps", "Walking"), c("maps", "Reverse")]),
    ("files", "open the council tax letter and the whitby photos", [c("files", "council tax"), c("files", "Whitby")]),
    ("shop", "put the honeycomb one in my basket and then show me the basket", [c("shop", "Add to basket: Russell"), c("shop", "Basket")]),
    ("trains", "only direct ones please, and show me later trains", [c("trains", "Direct trains"), c("trains", "Later trains")]),
    ("cal", "go to next week and show it as a month", [c("cal", "Next week"), c("cal", "Month")]),
    ("chat", "tell sue yes that's fine and then go back to iplayer", [r"type~(?i)yes", r"focus~(?i)iplayer|safari | open~(?i)safari"]),
    ("iplayer", "turn the subtitles on and play the village baking one", [c("iplayer", "Subtitles"), c("iplayer", "The Great Village")]),
    ("blank", "open safari and look up the weather in leeds", [r"url~(?i)weather"]),
    ("settings", "show me bluetooth and after that the network page", [c("settings", "Bluetooth"), c("settings", "Network")]),
    ("mail", "open carol's one and start a reply", [c("mail", "Carol"), r"look | key~(cmd|command)\+r | " + c("mail", "Reply")]),
]
HARMLESS = {"look", "done", "wait"}
def whole(case, acts):
    """Whether everything it wrote is right, not only the first line."""
    want = case[2] if isinstance(case[2], list) else [case[2]]
    # Writing nothing new ends the job, the same as saying it's done.
    if not want: return all(a and a.get("do") in HARMLESS for a in acts)
    left = list(want)
    for n, a in enumerate(acts):
        if left and right((case[0], case[1], left[0]), a): left.pop(0); continue
        # Opening the browser first, before going to a page in it, changes nothing.
        if a and (a.get("do") in HARMLESS and (n or len(want) > 1) or len(want) == 1 and isinstance(case[2], list) and a.get("do") == "open"): continue
        return False
    return not left

# Asking to be shown something, where drawing on the screen is right. Fixed before the first run.
SHOW = [
    ("letter", "where do I click to make it bold", f"mark:{e('letter', 'Bold')}"),
    ("letter", "how do I change the font", f"mark:{e('letter', 'Typeface')}"),
    ("shop", "circle the cheapest one", f"mark:{e('shop', 'Russell')}"),
    ("iplayer", "where are the subtitles", f"mark:{e('iplayer', 'Subtitles')}"),
    ("files", "underline the biggest file", f"mark:{e('files', 'Zoom')}"),
    ("maps", "show me how to add another stop", f"mark:{e('maps', 'Add destination')}"),
    ("chat", "draw an arrow to the button for calling her", f"mark:{e('chat', 'Voice call')}"),
    ("shop", "put a box around the red one", f"mark:{e('shop', 'Swan')} | mark:{e('shop', 'Add to basket: Swan')}"),
]
# Later steps: what was already done, then what's left (nothing, for a job that's finished). Fixed before the first run.
def j(**a): return __import__("json").dumps(a, separators=(",", ":"))
STEPS = [
    ("trains", "open the train times and only show direct ones", [c("trains", "Direct trains")], [j(do="focus", window="Leeds to York - Train times")]),
    ("cal", "go to next week and show it as a month", [], [j(do="click", id=e("cal", "Next week")), j(do="click", id=e("cal", "Month"))]),
    ("iplayer", "open iplayer and put on the baking one", [c("iplayer", "The Great Village")], [j(do="url", url="https://www.bbc.co.uk/iplayer")]),
    ("letter", "open a blank page and write dear sarah thank you for the flowers", ["type~(?i)dear sarah"], [j(do="open", app="TextEdit"), j(do="key", keys="cmd+n")]),
    ("shop", "put the red one in my basket and go to the basket", [c("shop", "Basket")], [j(do="click", id=e("shop", "Add to basket: Swan"))]),
    ("files", "go to my downloads and open the boiler quote", [c("files", "boiler quote")], [j(do="click", id=e("files", "Downloads"))]),
    ("maps", "find the way from leeds to whitby by public transport", [c("maps", "Public transport")], [j(do="url", url="https://www.google.co.uk/maps/dir/Leeds/Whitby")]),
    ("settings", "open settings and show me the bluetooth page", [c("settings", "Bluetooth")], [j(do="open", app="System Settings")]),
    ("news", "go on the bbc news and open the lighthouse story", [c("news", "Lighthouse")], [j(do="url", url="https://www.bbc.co.uk/news")]),
    ("chat", "tell sue yes he can borrow it", [], [j(do="type", text="Yes, he can borrow it.", enter=True, id=e("chat", "Type a message"))]),
]
# Eight more, written before the instructions said anything about carrying on had been tried.
STEPS2 = [
    ("cal", "go to the calendar and make a new event", [c("cal", "Create event") + r" | key~(cmd|command)\+n"], [j(do="focus", window="Calendar")]),
    ("trains", "swap the stations and show me later trains", [c("trains", "Later trains")], [j(do="click", id=e("trains", "Swap"))]),
    ("tube", "go on youtube and play the garden shed one", [c("tube", "Model railway")], [j(do="url", url="https://www.youtube.com")]),
    ("mail", "open my email and tell me when the dentist is", ["done~(?i)14|thursday"], [j(do="open", app="Mail")]),
    ("letter", "write see you on sunday and make it bold", [r"key~(cmd|command)\+a", r"key~(cmd|command)\+b | " + c("letter", "Bold")], [j(do="type", text="See you on Sunday", id="e10")]),
    ("chat", "send sue a message saying the ladder is in the garage", [], [j(do="type", text="The ladder is in the garage.", enter=True, id=e("chat", "Type a message"))]),
    ("shop", "find me kettles and only show ones in stock", [], [j(do="type", text="kettle", enter=True, id="e10"), j(do="click", id=e("shop", "In stock"))]),
    ("iplayer", "turn on the subtitles and carry on with the detective one", [c("iplayer", "Continue watching")], [j(do="click", id=e("iplayer", "Subtitles"))]),
]
# The only later steps the small model gets now: straight after opening something. Eight more, written before any was tried.
STEPS3 = [
    ("files", "open finder and show me the whitby photos", [c("files", "Whitby")], [j(do="open", app="Finder")]),
    ("shop", "go on the kettle shop and show me the red one", [c("shop", "Swan")], [j(do="url", url="https://www.example.com/kettles")]),
    ("mail", "go to my emails and open the one from the boiler people", [c("mail", "Yorkshire Boilers")], [j(do="focus", window="Inbox (6 messages)")]),
    ("maps", "look up the way to whitby and show me the satellite picture", [c("maps", "Show satellite")], [j(do="url", url="https://www.google.co.uk/maps/dir/Leeds/Whitby")]),
    ("cal", "open my calendar and tell me what's on tuesday", ["done~(?i)jean|lunch|fox"], [j(do="open", app="Calendar")]),
    ("settings", "open the settings and find me night shift", [c("settings", "Night Shift")], [j(do="open", app="System Settings")]),
    ("letter", "go to my letter and print it", [r"key~(cmd|command)\+p"], [j(do="focus", window="Untitled")]),
    ("iplayer", "go on iplayer and put the farm one on", [c("iplayer", "Escape to the Farm")], [j(do="url", url="https://www.bbc.co.uk/iplayer")]),
]
OPENED = [s for s in STEPS + STEPS2 if all('"do":"' + d + '"' not in x for x in s[3] for d in ("click", "type", "key"))]
def describe_step(case, most=30):
    screen, said = describe(case[0], case[1], most).split("\nUSER SAID: ")
    return f"The screen now:\n{screen}\nDone so far for this:\n" + "\n".join(case[3]) + f"\nCarry on until it's finished.\nUSER SAID: {said}"
HOW = [" draw ", " circle ", " underline ", " highlight ", " box around ", " arrow ", " point ", " mark ", " on my screen ", " on the screen ", " where is ", " where's ", " where are ", " where do ", " where can ", " how do ", " how can ", " how to ", " teach ", " explain ", " show me how ", " show me where ", " show me which "]
def shows(said):
    """The same choice as shown() in instant.rs."""
    s = " " + " ".join(re.sub(r"[^a-z0-9'.%]", " ", said.lower()).split()) + " "
    return any(h in s for h in HOW)

DULL = set("the a an that this one ones it its he she they his her of on in to with where who and no other play open put go click press video says my i".split())
def words(t): return [w.rstrip("s") for w in re.split(r"[^a-z0-9]+", t.lower()) if len(w) > 1 and w not in DULL]

def likely(all_, said, most):
    """The same choice as likely() in act.rs."""
    want = words(said)
    if len(all_) <= most or any(w in ("tab", "all", "every", "everything", "each") for w in want): return all_, 0
    v = sorted(enumerate(all_), key=lambda x: (-len([w for w in want if w in words(x[1][2])]), {"edit": 0, "tab": 2}.get(x[1][1], 1), x[1][6]))[:most]
    return [x[1] for x in sorted(v)], len(all_) - most

def describe(name, said, most=30):
    windows, controls = S[name]
    t = "SCREEN 1280x720\nWINDOWS (* is in front, then the most recently used first):\n" + "".join(f'{"*" if i == 0 else ""}"{w}" ({a})\n' for i, (w, a) in enumerate(windows))
    t += "The user's mouse is at 640,420\nCONTROLS in the front window:\n"
    keep, left = likely(controls, said, most)
    for i, kind, n, value, on, x, y in keep:
        t += f'{i} {kind} "{n[:80]}"' + (f' value "{value[:60]}"' if value else "") + (" selected" if on else "") + (f" @{x},{y}" if kind != "tab" else "") + "\n"
    if left: t += f"({left} more left out. Click those by x and y from the picture.)\n"
    return t + f"\nUSER SAID: {said}"

def right(case, a):
    """Whether this first action is one of the right ones."""
    screen, _, want = case
    if not isinstance(a, dict): return False
    do = a.get("do")
    for w in want.split(" | "):
        m = re.match(r"(click|close|type|mark):(e\d+)(?:~(.*))?$", w)
        if m:
            kind, i, rx = m.groups()
            if do != kind or (rx and not re.search(rx, str(a.get("text", "")))): continue
            el = next(x for x in S[screen][1] if x[0] == i)
            if a.get("id") == i: return True
            if kind == "mark":
                b = a.get("at") or []
                if len(b) == 4 and b[0] - 60 <= el[5] <= b[2] + 60 and b[1] - 25 <= el[6] <= b[3] + 25: return True
                continue
            if kind == "click" and a.get("name") and not a.get("id") and (str(a["name"]).lower() in el[2].lower() or el[2].lower() in str(a["name"]).lower()): return True
            if kind == "click" and "x" in a and not a.get("id") and abs(float(a["x"]) - el[5]) < 60 and abs(float(a.get("y") or 0) - el[6]) < 20: return True
            if kind == "type" and not a.get("id"): return True
            continue
        k, _, rx = w.partition("~")
        if k != do: continue
        if not rx: return True
        got = {"click": a.get("name"), "url": a.get("url"), "open": a.get("app"), "key": a.get("keys"), "done": a.get("say"), "focus": a.get("window"), "type": a.get("text"), "look": "", "ignore": ""}.get(k)
        if got is not None and re.search(rx, str(got).lower() if k in ("key", "click") else str(got)): return True
    return False

if __name__ == "__main__":
    sizes = [len(describe(s, q)) for s, q, _ in CASES]
    print("screen text, characters:", min(sizes), max(sizes), sum(sizes) // 40)
    # Every control that's wanted has to be on the list the AI is given, or in its picture.
    for s, q, w in CASES + NEW + NEW2:
        ids = re.findall(r"(?:click|type):(e\d+)", w); d = describe(s, q)
        if ids and not any(f"\n{i} " in d for i in ids): print("NOT LISTED:", s, "|", q, w)
    assert right(CASES[0], {"do": "click", "id": e("news", "Lighthouse")}) and not right(CASES[0], {"do": "click", "id": "e1"})
    assert right(CASES[38], {"do": "ignore"}) and right(CASES[28], {"do": "key", "keys": "cmd+p"}) and right(CASES[18], {"do": "done", "say": "The Russell Hobbs at 24.99"})
    print(describe("mail", CASES[8][1]))
