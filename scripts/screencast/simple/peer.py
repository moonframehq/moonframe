#!/usr/bin/env python3
"""The scripted agent of the Simple film: an ACP peer on stdin and stdout.

Sheprd's own Mockup agent only plays text. This one also shows tool calls,
asks for permission and writes the chat's window, so the film needs no model
and takes the same time each run. The windows in windows/ are from real chats
in Simple, or edited from one. Nothing here is the product: the app, its map,
the editors and the permission request are the real ones.
"""
import datetime, json, os, pathlib, re, shutil, subprocess, sys, threading, time, queue

HERE = pathlib.Path(__file__).resolve().parent
HOME = str(pathlib.Path.home())
SESSION = "film"
CWD = os.getcwd()
inbox, answers, cancelled = queue.Queue(), queue.Queue(), threading.Event()
calls = 0
PROMPT = ""  # of the turn it is


def send(message):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
    sys.stdout.flush()


def update(**fields):
    send({"method": "session/update", "params": {"sessionId": SESSION, "update": fields}})


def say(text, speed=1.0):
    """Streams `text` a few letters at a time."""
    for i in range(0, len(text), 9):
        if cancelled.is_set():
            return
        update(sessionUpdate="agent_message_chunk", content={"type": "text", "text": text[i:i + 9]})
        time.sleep(0.028 / speed)


def tool(title, kind, seconds, path=None, content=None, raw=None):
    global calls
    calls += 1
    call = {"toolCallId": f"call-{os.getpid()}-{calls}", "title": title, "kind": kind}
    if path:
        call["locations"] = [{"path": path}]
    if raw:
        call["rawInput"] = raw
    update(sessionUpdate="tool_call", status="in_progress", **call)
    time.sleep(seconds)
    update(sessionUpdate="tool_call_update", toolCallId=call["toolCallId"], status="completed",
           **({"content": content} if content else {}))


def window(name, seconds, stage=4):
    """Writes windows/NAME.luau as this chat's window, as far along as `stage` says."""
    text = (HERE / "windows" / f"{name}.luau").read_text().replace("{home}", HOME)
    text = text.replace("local TODAY = 4", f"local TODAY = {datetime.date.today().isoweekday()}")
    text = text.replace("local STAGE = 4", f"local STAGE = {stage}")
    path = os.path.join(CWD, "main.luau")
    old = pathlib.Path(path).read_text() if os.path.exists(path) else None
    diff = [{"type": "diff", "path": path, "oldText": old, "newText": text}]
    threading.Timer(max(0, seconds - 0.4), lambda: pathlib.Path(path).write_text(text)).start()
    tool("Write main.luau", "edit", seconds, path, diff)


def ask(title, command):
    """Asks the user to allow `command`; whether they did."""
    global calls
    calls += 1
    call = {"toolCallId": f"call-{os.getpid()}-{calls}", "title": title, "kind": "execute",
            "status": "pending", "rawInput": {"command": command}}
    update(sessionUpdate="tool_call", **call)
    send({"id": f"ask-{calls}", "method": "session/request_permission", "params": {
        "sessionId": SESSION, "toolCall": call, "options": [
            {"optionId": "yes", "name": "Yes", "kind": "allow_once"},
            {"optionId": "no", "name": "No", "kind": "reject_once"}]}})
    outcome = (answers.get().get("result") or {}).get("outcome") or {}
    allowed = outcome.get("optionId") == "yes"
    update(sessionUpdate="tool_call_update", toolCallId=call["toolCallId"],
           status="completed" if allowed else "failed")
    return allowed


class Server:
    """One of the MCP servers Simple gives this chat's agent, by name: what it
    does in the app is done by the app itself, as for any agent."""

    def __init__(self, name):
        told = json.loads(os.environ.get("MOONFRAME_RECORDING_MCP") or "[]")
        spec = next(one for one in told if one["name"] == name)
        env = {**os.environ, **{one["name"]: one["value"] for one in spec.get("env") or []}}
        self.asked = 0
        self.process = subprocess.Popen([spec["command"], *spec["args"]], env=env, text=True,
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        self.request("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                    "clientInfo": {"name": "film", "version": "1"}})
        self.write({"method": "notifications/initialized"})

    def write(self, message):
        self.process.stdin.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
        self.process.stdin.flush()

    def request(self, method, params):
        self.asked += 1
        self.write({"id": self.asked, "method": method, "params": params})
        for line in self.process.stdout:
            answer = json.loads(line)
            if answer.get("id") == self.asked:
                return answer.get("result") or {"isError": True, "content": [{"text": str(answer)}]}
        raise RuntimeError("the server ended")

    def call(self, tool, **arguments):
        result = self.request("tools/call", {"name": tool, "arguments": arguments})
        text = "\n".join(part.get("text", "") for part in result.get("content") or [])
        if result.get("isError"):
            raise RuntimeError(f"{tool}: {text}")
        return text


# The scenes, by words in the prompt ---------------------------------------
def ideas():
    say("IDEA: Weekend in Big Sur | Plan a weekend trip from San Francisco to Big Sur, with the stops on a map.\n"
        "IDEA: Rent or buy? | Should I rent or buy a home?\n"
        "IDEA: Bakery orders | Draw how an order moves through my bakery.\n"
        "IDEA: A bakery website | Build a small website for my bakery, Crumb.", 9)


def sky():
    time.sleep(0.7)
    say("Sunlight is a mix of every color. As it crosses the air, tiny molecules scatter **blue light** "
        "far more than red, so blue reaches your eyes from every direction.\n\nAt sunset the light crosses "
        "much more air. Most of the blue is scattered away before it gets to you, and the reds are left.")


def trip():
    time.sleep(0.5)
    say("I'll put it on a map.\n\n")
    window("trip", 1.6)
    say("I opened a map from San Francisco to Big Sur, down Highway 1.\n\n"
        "- Saturday: lunch in Monterey, a cliff walk at Point Lobos, then Bixby Bridge.\n"
        "- Sunday: a slow morning in Big Sur, and home.\n\n"
        "Click a stop for photos. Do you want one night there, or two?\n\n"
        "::next Add a budget in a tab beside the map\n::next Make it two nights")


def budget():
    time.sleep(0.4)
    window("trip-budget", 1.5)
    say("The budget is in a tab beside the map. Drag **Nights** and **People**, and it adds up again.\n\n"
        "The prices are examples, so tell me yours.\n\n"
        "::next Add a packing list\n::next Find a cheaper hotel\n::next Look for a place to eat in Carmel")


def packing():
    time.sleep(0.5)
    window("trip-packing", 1.6)
    say("There's a packing list in its own tab. It's often foggy on that coast, so I put the warm things first.\n\n"
        "::next Plan Sunday hour by hour")


def sunday():
    time.sleep(1.4)
    window("trip-sunday", 1.5)
    say("Sunday has its own tab: the beach in the morning, and home by five.")


def rent():
    time.sleep(0.5)
    say("I'll set up a calculator you can put your own numbers into.\n\n")
    tool("Read slider.luau", "read", 0.4, HOME + "/slider.luau")
    tool("Read line-chart.luau", "read", 0.4, HOME + "/line-chart.luau")
    window("rent", 1.6)
    say("It mostly depends on how long you'll stay. **If you might move within about five years, rent.** "
        "If you'll stay longer and can afford it, buying often wins.\n\nThe figures are examples, "
        "so drag the sliders to match your situation.")


def room():
    time.sleep(0.4)
    window("rent-room", 1.5)
    say("The room has its own slider and its own line on the chart, and your other numbers are as you left them.")


def homes():
    time.sleep(0.4)
    window("rent-homes", 1.7)
    say("Each home has a card with its own price, and the chart shows both. I hid the other settings, "
        "and still use their values.\n\nChange a price to see which one comes out ahead.")


def order():
    time.sleep(0.5)
    window("order", 1.6)
    say("Here's an order, from the website to the door. You can move, rename and add things yourself, "
        "and I'll see the diagram as you left it.")


def text():
    time.sleep(0.4)
    tool("Look at the window", "read", 0.5)
    window("order-text", 1.5)
    say("I added the text message before pickup. **Deliver** is where you put it.")


def news():
    time.sleep(0.4)
    window("news", 1.3)
    say("I opened a reader on NASA's technology news. It checks for new articles by itself.\n\n"
        "Click one to read it, or name another site to follow.")


def factory():
    time.sleep(0.5)
    window("factory", 1.6)
    say("Your factory is in the bar on the left: what's planned, being built, waiting for review and shipped.\n\n"
        "Approve things there, or tell me and I'll do it.")


def approve():
    """Uses the window as the user would: the pointer seen is the app's own."""
    time.sleep(0.4)
    app = Server("moonframe-app")
    mine = os.path.basename(CWD)
    app.call("appear", name="Agent", color="amber")
    for title, button in (("Login fix", "Approve"), ("Faster search", "Approve"), ("Dark mode", "Start")):
        app.call("act", mod=mine, ref=button_of(app.call("look", mod=mine), title, button), action="click")
        time.sleep(0.9)
    say("The login fix and the faster search are live, and Mika started on dark mode.")


def ship():
    time.sleep(0.5)
    shutil.rmtree(READY, ignore_errors=True)
    window("ship", 1.6)
    say("Ship 2.0 is in the bar on the left: the code, the tests and the release notes.\n\n"
        "The team can work here together. **Ship it** is yours to click.")


# Three chats use the window at once ----------------------------------------
READY = HERE / "ready"


def together_in_it(name, color, cursor, steps, done):
    """This chat's part of the release: it starts once all three were asked."""
    READY.mkdir(exist_ok=True)
    (READY / name).touch()
    while len(list(READY.iterdir())) < 3 and not cancelled.is_set():
        time.sleep(0.1)
    app = Server("moonframe-app")
    mod = re.search(r'"id":"([\w-]+)"[^{}]*"title":"Ship 2.0"', app.call("look")).group(1) + "#shown"
    while f"# {mod}\n" not in app.call("look"):  # until the user opens it
        time.sleep(0.15)
    app.call("appear", name=name, color=color, cursor=cursor)
    # Wait before each action. The delay is relative to this agent's previous
    # result, so a slow test never holds up a review or a note.
    for delay, title, button, action in steps:
        if cancelled.wait(delay):
            return
        ref = button_of(app.call("look", mod=mod), title, button)
        app.call("act", mod=mod, ref=ref, **action)
    say(done)


def ship_code():
    reviews = [(1.83, "Login fix"), (0.24, "Offline sync"), (1.41, "Photo upload")]
    together_in_it("Code", "violet", "arrow",
                   [(delay, title, "Approve", {"action": "click"}) for delay, title in reviews],
                   "All three fixes are approved.")


def ship_tests():
    tests = [
        (0.42, "Upgrade from 1.9"),
        (0.64, "Work with no network"),
        (1.60, "Send 200 photos"),
        (2.62, "Start on an old Mac"),
    ]
    together_in_it("Tests", "blue", "dot",
                   [(delay, title, title, {"action": "click"}) for delay, title in tests],
                   "All four tests pass, and they're ticked in Ship 2.0.")


def ship_notes():
    notes = [
        (0.94, "New", "Work offline, and sync when you're back."),
        (1.48, "Better", "Photos upload three times faster."),
        (2.25, "Fixed", "You stay signed in after an update."),
    ]
    together_in_it("Docs", "amber", "pen",
                   [(delay, title, "Nothing yet", {"action": "fill", "value": value})
                    for delay, title, value in notes],
                   "The release notes are written, in Ship 2.0.")


def button_of(seen, title, button):
    """The ref of the first `button` after `title`."""
    below = False
    for line in seen.splitlines():
        found = re.search(r"\[(?:ref=)?([^\]\s]+)\]", line)
        below = below or title in line
        if below and button in line and found:
            return found.group(1)
    raise RuntimeError(f"no {button} for {title} in:\n{seen}")


def mission():
    time.sleep(0.5)
    window("mission", 1.6)
    say("Here are all six, with what each one is doing and what it has cost today.")


def lineage():
    time.sleep(0.4)
    window("lineage", 1.6)
    say("Now it's a map. A line lights up when one agent tells another something.")


def every_morning():
    time.sleep(0.5)
    zone = os.path.realpath("/etc/localtime").split("zoneinfo/")[-1]
    Server("moonframe-scheduler").call("schedule_propose", request_id=f"nasa-{os.getpid()}", plan={
        "title": "NASA news, every morning",
        "trigger": {"kind": "calendar", "days": "daily", "time": "09:00", "zone": zone},
        "action": {"id": "source.latest", "version": 1, "input": {"source": "simple-feeds"}},
        "delivery": {"kind": "wake_conversation", "target": "current", "when": "changed", "mode": "repeat",
                     "instruction": "Sum up the new articles in a few lines.", "expires_in": "30d",
                     "limits": {"turns": 1, "wall_seconds": 300}},
        "baseline": "from_activation", "missed": "latest"})
    say("I can look at 9 every morning, and sum up what's new here. **Approve it in Schedules** and it starts tomorrow.")


def drawn():
    time.sleep(0.5)
    window("brew", 1.6)
    say("Here's your drawing as a window: the timer on the left, the steps beside it, and Start under them.")


def home():
    time.sleep(0.5)
    window("home", 1.6)
    say("Your home has what shipped overnight and what needs you. Bookmark it to see it each time Simple opens.")


def plugin():
    time.sleep(0.4)
    app = Server("moonframe-app")
    if "is on" not in app.call("run", mod="app:plugins", command="turn_on", value="crew"):
        raise RuntimeError("Crew is not on")
    say("Crew is on. Open Home, and say what you want looked after.")


# What the agent proposes for Crew: a clipboard with a face.
REVIEWER = {
    "name": "Reviewer", "about": "Tells you which pull requests wait for you, and why.", "color": "violet",
    "round": [[17, 3, 14, 9, 3], [21, 1, 6, 5, 3]],
    "pixel": ["....dddd....", "....dddd....", ".##########.", ".##########.", ".##########.", ".##e####e##.",
              ".##e####e##.", ".##########.", ".##########.", ".##########.", ".##########.", "............"],
    "line": [[8, 10, 40, 10, 40, 45, 8, 45, 8, 10], [18, 10, 18, 4, 30, 4, 30, 10]], "eyes": [18, 30, 23]}


def crew():
    time.sleep(0.5)
    app = Server("moonframe-app")
    shown = re.search(r"\d+:[0-9A-Za-z-]+", chat_shown(app.call("look")))
    say("I'll keep an eye on them. First, a name and a face.\n\n")
    app.call("run", mod="crew", command="propose_crew", value=f"{shown.group(0)} {json.dumps(REVIEWER)}")
    say("Each morning I'll tell you which ones wait for you, and why.")


def chat_shown(seen):
    """The part of what the app tells that is about the chat on show."""
    at = seen.index("shown")
    return seen[seen.rindex("id", 0, at):]


# What the made-up logs ask for again and again (logs.py), and what to remember.
WANTS = [("Keep it short", "The user likes short answers.", "answers"),
         ("Always run the tests", "The user wants the tests run before work is called done.", "code"),
         ("never npm", "The user's projects use pnpm, never npm.", "code"),
         ("without asking me", "The user wants to be asked before a new library is added.", "code"),
         ("small commits", "The user prefers small commits, each with one change.", "code"),
         ("metric units", "The user prefers metric units.", "writing")]


def learned():
    """Which of the numbered chats ask for each thing."""
    chats = re.split(r"\n(?=\[\d+\])", PROMPT.split("<chats>")[-1].split("</chats>")[0].strip())
    for words, memory, _ in WANTS:
        found = [re.match(r"\[(\d+)\]", chat).group(1) for chat in chats if words in chat]
        if found:
            say(f"MEMORY: {memory} | {', '.join(found)} | lasting\n", 9)


def together():
    for words, memory, topic in WANTS:
        found = re.findall(r"\[(\d+)\] " + re.escape(memory), PROMPT)
        if found:
            say(f"KEEP: {memory} | {', '.join(found)} | {topic} | plain | -\n", 9)


def disk():
    time.sleep(0.5)
    tool("du -sh ~/*", "execute", 0.8, raw={"command": "du -sh ~/*"})
    window("disk", 1.4)
    say("Footage takes the most room on this computer: 412 GB, half of it older than a year.")


def stages(name):
    """Builds a window piece by piece, so that it is seen being built."""
    time.sleep(0.4)
    for stage in (1, 2, 3, 4):
        window(name, 1.5, stage)


# Only for the opening's grid (windows.py): no scene of the film shows these.
def drums():
    window("drums", 1.0)
    say("Here's a slow, late-night groove at 96 bpm. Click a square to add or remove a hit.\n\n"
        "Want it busier, or a second bar?", 4)


def recipe():
    window("recipe", 1.0)
    say("Blueberry pancakes, for four. Drag **People** and the amounts follow.\n\n"
        "Check off each step as you cook.", 4)


def invoice():
    window("invoice", 1.0)
    say("The invoice is ready to check. Change the hours under it, and the total follows.\n\n"
        "I set it due in 30 days. Is that what you agreed on?", 4)


def colors():
    window("colors", 1.0)
    say("Five colors, from the kiln to the glaze. Click one to try it on the button and the card.\n\n"
        "Kiln is the one to use for anything people click.", 4)


# For the six desktops (together.py).
def planets():
    stages("planets")
    say("All eight, at their real sizes beside each other. Pick one to compare it with Earth.", 4)


def chess():
    stages("chess")
    say("White wins in one move. Click a piece, then the square it goes to.\n\n"
        "Ask for a hint if you're stuck.", 4)


def poster():
    stages("poster")
    say("Here's the poster. Too loud?", 4)


def blossoms():
    stages("blossoms")
    say("Five places, in the order to ride between them.\n\n"
        "They bloom at different times, so tell me when you're going.", 4)


def piano():
    stages("piano")
    say("Four chords that go round. Click one to see its keys.", 4)


def cafe():
    stages("cafe")
    say("Saturday is your best day, and 9 in the morning your busiest hour.\n\n"
        "These are example figures. Give me your export and I'll use it.", 4)


def bakery():
    root = pathlib.Path(HOME, "Projects", "crumb")
    time.sleep(0.5)
    say("I'll make a project for it first.\n\n")
    if not ask("Create the project", "mkdir -p ~/Projects/crumb && git init ~/Projects/crumb"):
        return say("Then I'll leave your files alone.")
    root.mkdir(parents=True, exist_ok=True)
    subprocess.run(["git", "init", "-q", str(root)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for name in ("index.html", "style.css"):
        text = (HERE / "site" / name).read_text()
        (root / name).write_text(text)
        tool(f"Write {name}", "edit", 0.7, str(root / name),
             [{"type": "diff", "path": str(root / name), "oldText": None, "newText": text}])
    subprocess.Popen(["/usr/bin/python3", "-m", "http.server", "8123", "--bind", "127.0.0.1", "-d", str(root)],
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    time.sleep(0.6)
    window("bakery", 1.2)
    say("Your bakery has a page. The files are on the left, with an editor and a shell, and the page is in a window of its own.\n\n"
        "Change the code yourself, or tell me what to change.")


def page():
    time.sleep(0.4)
    window("bakery-page", 1.2)
    say("The code is hidden, and still there. Your page is here now, with a terminal under it.\n\n"
        "Tell me what to change on the page, or ask for the editor again.")


# Whole phrases: the brief that goes with a chat's first prompt has many words.
SCENES = [("lines one person typed", learned), ("numbered notes about one person", together),
          ("Turn on Crew", plugin), ("join my crew", crew), ("IDEA:", ideas), ("room I'd rent out", room), ("two homes side by side", homes),
          ("Why is the sky blue", sky), ("Add a budget", budget), ("Add a packing list", packing),
          ("Plan Sunday", sunday),
          ("weekend trip from San", trip), ("rent or buy a home", rent), ("text message when", text),
          ("how an order moves", order), ("website for my bakery", bakery),
          ("Hide the code", page), ("news from NASA", news), ("factory for my agents", factory),
          ("Approve the login fix", approve),
          ("window to ship version 2.0", ship), ("Approve the fixes in Ship 2.0", ship_code),
          ("Do the tests in Ship 2.0", ship_tests), ("release notes in Ship 2.0", ship_notes), ("Show every agent at work", mission),
          ("who started whom", lineage), ("Every morning at 9", every_morning), ("from my drawing", drawn),
          ("custom home screen", home), ("taking the most space", disk),
          ("drum pattern", drums), ("blueberry pancakes", recipe), ("invoice for the library", invoice),
          ("colors for my pottery", colors),
          ("planets at their real size", planets), ("chess puzzle", chess),
          ("poster for our gig", poster), ("cherry blossoms", blossoms), ("jazz chords", piano),
          ("café's sales", cafe)]


def turn(request):
    global PROMPT
    cancelled.clear()
    PROMPT = prompt = "\n".join(b.get("text", "") for b in request["params"]["prompt"])
    for words, scene in SCENES:
        if words in prompt:
            scene()
            break
    else:
        say("I only know the prompts of the film.")
    send({"id": request["id"], "result": {"stopReason": "cancelled" if cancelled.is_set() else "end_turn"}})


def read():
    global CWD
    for line in sys.stdin:
        message = json.loads(line)
        method = message.get("method")
        if method is None:
            answers.put(message)
        elif method == "initialize":
            send({"id": message["id"], "result": {"protocolVersion": 1, "agentCapabilities": {}, "authMethods": []}})
        elif method == "session/new":
            CWD = message["params"].get("cwd") or CWD
            send({"id": message["id"], "result": {"sessionId": SESSION, "modes": {
                "currentModeId": "default", "availableModes": [
                    {"id": "default", "name": "Ask First"}, {"id": "acceptEdits", "name": "Accept Edits"},
                    {"id": "plan", "name": "Plan"}]}}})
        elif method == "session/prompt":
            inbox.put(message)
        elif method == "session/set_mode":
            send({"id": message["id"], "result": {}})
            update(sessionUpdate="current_mode_update", currentModeId=message["params"]["modeId"])
        elif method == "session/cancel":
            cancelled.set()
        elif "id" in message:
            send({"id": message["id"], "error": {"code": -32601, "message": "not in the film"}})
    inbox.put(None)


threading.Thread(target=read, daemon=True).start()
while (request := inbox.get()) is not None:
    turn(request)
