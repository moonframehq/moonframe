# Send a UI as a Mac app

Simple can make a saved UI into a Mac app of its own. It opens without Simple,
without an account and without a network, keeps what its owner puts in it, and
comes as a disk image you can send.

It differs from the two other ways to use a saved UI elsewhere:

- **Install as App…** puts an icon in your own list of apps that opens the UI
  in your Simple.
- **Share…** saves a `.simple` file, which the other person opens in theirs.

## Export one

1. Save the window you made with the bookmark at its top, then open **Saved
   UIs** (Shift-Cmd-Y).
2. Choose **… → Export Mac App…** on its card. It is there on a Mac, when your
   Simple came with the player that goes in the app.
3. Give it a name, a version and an icon: a symbol on a color, or a picture.
4. Choose what it starts with:
   - **Use the app’s built-in values** starts it as a new window of this UI.
   - **Include saved values** starts it with what the window had when you
     saved it. Open **Look Through the Saved Values** and read them first.
5. Click **Preview**. Simple checks the app, then opens it. Try it: what you
   change there is thrown away as it closes.
6. Click **Export…** and pick where to save the `.dmg`.

<img src="screenshots/export-mac-app/preview-approved-light.png" alt="The Export Mac App sheet after a preview: the app's name, icon and version, what it starts with, and the Export button" width="454">

What you export is what you previewed. After any change in the sheet, or to
the saved UI, preview it again. Whoever gets the image opens it and drags the
app to Applications.

## What others can read

Anyone with the app can read the UI's code, and what it starts with. That
holds whichever values you chose: a name, a price or a row written into the
code is in the app. Your chat, the name of your folders, and changes you did
not save are not. Simple lists files of the window it left out.

## The first time someone opens it

The app is signed for its own integrity only, not with an Apple Developer ID,
and Apple has not checked it. On a Mac that downloaded it, macOS says the app
was not opened, and offers only to close the message or move the app to the
Trash. Its owner clicks **Done**, then allows it once in **System Settings >
Privacy & Security**. Tell them to expect that.

## What can be an app

The app holds one window and the components Simple brings. A UI that reads from
an account, a file, the web or a plugin, or that runs a terminal, cannot be one
yet. Simple says which file and line to change, and how. Ask the chat you made
it in to do so, update the saved UI, and export again.

The check makes the changes it knows how to make in a test copy, opens it
again, and tells you when they were still there. Try the parts you care about
yourself in the preview.

## Update it

Export the same saved UI again. It is the same app with the next build number,
so the new one replaces the old one in Applications and keeps what its owner
put in it. Starting values are only for the first time it opens. Renaming the
saved UI, or the app, changes nothing of that.

Choose **Export as New App** for one that lives beside the first, with data of
its own. It is a saved UI of its own from then on, and so are its updates.

Who the app is stays in your Simple. Delete the saved UI and you can no longer
update that app: one exported from a new saved UI, even of the same window, is
another app.

## If it is interrupted

An export that is stopped or fails leaves no image, and the file you chose to
replace stays as it was until the new one is whole. If Simple closes while it
saves, it looks for the image at the next start. When it cannot tell, say
because the disk is not connected, the sheet says so: **Look Again** once the
disk is back, or **Forget That Export** to go on. Neither changes the file
there. A build number is used once, so a stopped export skips one.
