"""What the film's made-up agents say to each other, for logs.py: Agent Talk
lists it. By the chat's title: its reply, and by the sub-agent's name what it
is asked and what it answers.
"""

REPLIES = {
    "Add an order form": "The order form is on the page. It checks the phone number, and sends you a test order.",
    "Photos load too slowly": "The photos were four times too large. The page now opens in 0.8 seconds, down from 3.1.",
    "Fix the menu on phones": "The menu opens and closes on small screens again. I checked it at three widths.",
    "Opening hours in the footer": "The hours are in the footer, and Sunday says closed.",
    "Translate the menu into French": "The menu is in French at /fr. Two names have no good translation, so I kept them.",
    "Try a darker header": "The header is darker. The logo needed a lighter version, which I added.",
    "Import my old recipe cards": "212 cards are in. Nine have no amounts, and are listed in review.md.",
    "Search by ingredient": "You can search for two ingredients at once now.",
    "Scale amounts for more people": "Amounts scale from 1 to 24 people, and eggs stay whole.",
    "Print a card": "A card prints on one page, without the buttons.",
    "Draw the elevation profile": "The profile is under the map. Move along it, and the point moves on the trail.",
    "Read GPX files": "GPX files open, with their waypoints.",
    "Offline tiles": "The map works offline for the area you save. 40 km around you takes 85 MB.",
    "Find the memory leak": "Found it: closed maps kept their tiles. Memory stays at 140 MB now.",
    "Snap a route to paths": "Routes follow the paths. Where there is none, the line is dashed.",
    "Faster zooming": "Zooming takes 6 ms a frame, down from 19.",
    "Show huts and water": "Huts and springs show from zoom 13 on.",
    "A low-pass filter": "The filter is in, with cutoff and resonance.",
    "Tune the envelope": "The attack starts at 2 ms now, and the release no longer cuts off.",
    "Record to a file": "It records to WAV, at 48 kHz.",
    "Why does it click at the start?": "The first sample jumped from zero. It fades in over 2 ms now.",
    "Group photos by day": "4,310 photos in 212 days. Trips that pass midnight stay together.",
    "Find duplicates": "126 duplicates. I moved none of them: the list is in duplicates.csv.",
    "Read dates from the files": "Dates come from the camera, then from the file's name.",
    "Undo a move": "Every move can be undone, also after a restart.",
    "Move backups to the new disk": "Backups go to the new disk since 02:00. The old one still has last week.",
    "Renew the certificate": "The certificate is good until March, and renews on its own.",
    "Watch the disk space": "You get a note when less than 50 GB is free.",
    "Check the references": "Three references had the wrong year. I corrected them.",
    "Redraw figure 4": "Figure 4 is redrawn, with the units on both axes.",
    "Tidy chapter two": "Chapter two is 400 words shorter. No claim was dropped.",
}

HELPERS = {
    "Look for the slow part": ("Measure each step, and tell me which one takes longest. Change nothing.",
                               "Loading takes 71% of the time. It reads the same file four times."),
    "Write the tests": ("Write tests for the new code, with the empty and the very large case.",
                        "Nine tests, all pass. The empty case failed at first: see line 41."),
    "Review the change": ("Read the change as if you had to maintain it. What would you send back?",
                          "Two things: an error is dropped in save(), and one name says the opposite of what it does."),
    "Read the docs": ("Find out what the docs say about limits, and quote the lines.",
                      "At most 100 a minute, and 5 MB each. The page was updated last month."),
    "Try another way": ("Do it without the library, and compare the two.",
                        "It works in 60 lines, and is twice as fast. I'd keep this one."),
    "Check it on a phone": ("Open it at 390 pixels wide, and send me what looks wrong.",
                            "One button is under the keyboard. Everything else fits."),
    "Compare two libraries": ("Compare the two on size, speed and open bugs. One table, please.",
                              "The smaller one wins on all three, but has no types."),
}

# What a chat adds while its sub-agent works, and hears back from it.
MORE = [("Also look at the case with no network.", "Will do. It hangs there: I'm adding a time limit."),
        ("The user wants no new library.", "Understood, I'll use what is there."),
        ("Are you still on it? The tests are waiting.", "Nearly done, two files left."),
        ("The user is back at 3. Send me what you have by then.", "Here is the first half. The rest needs another look."),
        ("Can you say it in one line? I'm writing the summary.", "It was slow because it read everything twice."),
        ("Skip the old format, nobody has it any more.", "Good, that removes 200 lines."),
        ("Leave the settings page alone, another agent is on it.", "OK, I only touch the list.")]

# The turns after a chat's first, and its replies before its last.
NEXT = ["Looks good. Can you check it on a real file too?", "Go on, and commit when it works.",
        "What is left to do?"]
DONE = ["A first version works. I kept it small, so you can look at it before I go on.",
        "It holds on a real file too. One case was missing, and is handled now.",
        "Committed. I'm tidying up, then I'm done."]
