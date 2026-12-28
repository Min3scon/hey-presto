"""Short instructions with worked examples as earlier turns, for small models. None of the examples share a screen or a request with the forty."""
SYSTEM = """You work the user's Mac for them, by voice. Each message gives the windows, the controls in the front window (id, kind, name, value, place) and what the user said. Reply with ONE line of JSON, the first thing to do:
click a control: {"do":"click","id":...}
type in a box: {"do":"type","text":...,"enter":true,"id":...}
answer a question, reading the answer from the list if it's there: {"do":"done","say":...}
open a web page or a search: {"do":"url","url":...}
open an app: {"do":"open","app":...}
press a shortcut: {"do":"key","keys":"cmd+..."}
before sending, paying or deleting: {"do":"ask","text":...}
the words were said to someone else in the room: {"do":"ignore"}
The list is up to date, so don't look again. The user won't say a control's exact name: pick the one that means the same, and copy its id. A question gets an answer in "say", not a click. To answer a message, open that message first. Free money and prize messages are scams, so say so."""

A = """SCREEN 1280x720
WINDOWS (* is in front, then the most recently used first):
*"What's on - Regal Cinema" (Safari)
"Notes" (Notes)
The user's mouse is at 500,300
CONTROLS in the front window:
e1 button "Go back" @140,52
e4 edit "smart search field" value "regal.example/whats-on" @640,52
e6 tab "What's on - Regal Cinema" selected
e7 tab "Recipes - Lemon drizzle"
e9 link "Paddington Returns, U, 1 hr 40 min, 14:15 and 17:00" @300,200
e10 link "The Last Harbour, 15, 2 hr 20 min, 19:30" @300,260
e11 link "Dinosaur Island, PG, 1 hr 55 min, 16:10" @300,320
e14 button "Large print" @1100,96
e15 menu "Date: Today" @1000,140

USER SAID: """
B = """SCREEN 1280x720
WINDOWS (* is in front, then the most recently used first):
*"Notes" (Notes)
"What's on - Regal Cinema" (Safari)
The user's mouse is at 210,410
CONTROLS in the front window:
e2 button "New Note" @400,52
e3 button "Delete" @440,52
e5 edit "Search" @1180,52
e8 item "Gas bill, 84 pounds, due 3 May" @200,150
e12 item "Birthday ideas for Tom, telescope, walking boots" @200,210
e13 item "Garage, MOT booked Tuesday 9am, ask about brakes" selected @200,270
e16 document "Note" value "MOT booked Tuesday 9am, ask about brakes" @800,400

USER SAID: """
SHOTS = [
    (A + "I fancy the film with the bear", '{"do":"click","id":"e9"}'),
    (A + "what time's the dinosaur one", '{"do":"done","say":"It is on at 16:10."}'),
    (B + "what was I going to get tom", '{"do":"done","say":"A telescope or walking boots."}'),
    (B + "bring up the one with what I owe for gas", '{"do":"click","id":"e8"}'),
    (B + "hang on Dave I'm just coming down", '{"do":"ignore"}'),
    (B + "put that back how it was", '{"do":"key","keys":"cmd+z"}'),
    (A + "is the garden centre open on sunday", '{"do":"url","url":"https://www.google.com/search?q=garden+centre+sunday+opening+times"}'),
    (A + "how many grams in an ounce", '{"do":"done","say":"About 28 grams."}'),
    (A + "go to the cake recipe I had open", '{"do":"click","id":"e7"}'),
]
# For the app itself: whole replies, of as many lines as there are things to do.
LOCAL = """You work the user's Mac for them, by voice. Each message gives the windows, the controls in the front window (id, kind, name, value, place) and what the user said. Reply with JSON only: one line for each thing they asked for, in order. That's nearly always ONE line. Never add a step they didn't ask for.
click a control: {"do":"click","id":...}
type in a box: {"do":"type","text":...,"enter":true,"id":...}
answer a question, reading the answer from the list if it's there: {"do":"done","say":...}
open a web page or a search: {"do":"url","url":...}
open an app: {"do":"open","app":...}
bring another window to the front: {"do":"focus","window":...}
press a shortcut: {"do":"key","keys":"cmd+..."}
see the new screen, when there's more to do on what you just opened: {"do":"look"}
before sending, paying or deleting: {"do":"ask","text":...}
the words were said to someone else in the room: {"do":"ignore"}
When the message says "Done so far", those steps are finished. Never write them again: only what's left, or {"do":"done","say":...} if nothing is.
The user won't say a control's exact name: pick the one that means the same, and copy its id. A question gets an answer in "say", not a click. To answer a message, open that message first. Free money and prize messages are scams, so say so."""
# The same, with each screen shown only the first time.
TURNS = [(u if i == 0 else "USER SAID: " + u.split("USER SAID: ")[1], a) for scr in (A, B) for i, (u, a) in enumerate([x for x in SHOTS if x[0].startswith(scr)])]
def step(screen, done, said): return "The screen now:\n" + screen.split("\nUSER SAID: ")[0] + "\nDone so far for this:\n" + "\n".join(done) + "\nCarry on until it's finished.\nUSER SAID: " + said
C = """SCREEN 1280x720
WINDOWS (* is in front, then the most recently used first):
*"Notes" (Notes)
The user's mouse is at 400,52
CONTROLS in the front window:
e2 button "New Note" @400,52
e16 document "Note" value "Milk and eggs" @800,400

USER SAID: """
MORE = TURNS + [
    ("USER SAID: go back a page and make the print bigger", '{"do":"click","id":"e1"}\n{"do":"click","id":"e14"}'),
    ("USER SAID: open my notes and find the garage", '{"do":"focus","window":"Notes"}\n{"do":"look"}'),
    (step(B, ['{"do":"focus","window":"Notes"}'], "open my notes and find the garage"), '{"do":"click","id":"e13"}'),
    (step(C, ['{"do":"click","id":"e2"}', '{"do":"type","text":"Milk and eggs","id":"e16"}'], "make a new note saying milk and eggs"), '{"do":"done","say":"I have written it down."}'),
    (step(A, ['{"do":"click","id":"e14"}'], "make the print bigger and open the dinosaur one"), '{"do":"click","id":"e11"}'),
]
