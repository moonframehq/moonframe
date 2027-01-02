"""Three illustrated explanations using the same type and palette as the film."""
import subprocess

import look

CARDS = {
    "release": ("Ship 2.0", "Three agents share one release window", [
        ("Code", "Review the fixes", "Login, sync and photos"),
        ("Tests", "Check the build", "Upgrades and offline use"),
        ("Docs", "Write release notes", "What changed for users"),
    ], "You decide when to ship.", False),
    "local": ("A local model", "Run a model on your Mac with OpenCode or Pi", [
        ("Simple", "Choose OpenCode", "Start a chat"),
        ("OpenCode", "Select the model", "Ollama on localhost"),
        ("Ollama", "Run Qwen Coder", "Weights from Hugging Face"),
    ], "Example download     ollama pull hf.co/Qwen/Qwen2.5-Coder-1.5B-Instruct-GGUF:Q4_K_M", True),
    "architecture": ("Inside a plugin", "How a plugin with a WebAssembly provider works", [
        ("Simple", "Draws the view", "Sends clicks and input"),
        ("Luau", "Updates the view", "Calls the provider"),
        ("WebAssembly", "Runs in a sandbox", "Compiled from Rust"),
    ], "The provider returns data to Luau. Simple redraws the parts that changed.", True),
}


def draw(name, work):
    title, subtitle, rows, footer, arrows = CARDS[name]
    args = ["magick", "-size", "1920x1080", f"xc:{look.BLUE}"]

    def label(words, size, x, y, color, weight=look.MEDIUM, limit=1680):
        line = look.text(words, size, work / f"{name}-{y}-{x}.png", weight, -0.015, color)
        width = int(subprocess.check_output(["magick", "identify", "-format", "%w", line]))
        args.extend([line, "-geometry", f"{min(width, limit)}x+{x}+{y}", "-composite"])

    label(title, 124, 112, 100, look.CREAM, look.HEAVY)
    label(subtitle, 54, 120, 266, "#ffffff")
    for i, (heading, action, detail) in enumerate(rows):
        x = 120 + i * 590
        args.extend(["-fill", look.CREAM, "-draw", f"roundrectangle {x},426 {x+500},780 30,30",
                     "-fill", look.STRIPES[i+1], "-draw", f"roundrectangle {x+32},467 {x+114},479 6,6"])
        label(heading, 56, x+32, 508, look.BLUE, look.HEAVY, 436)
        label(action, 39, x+32, 626, look.BLUE, look.BOLD, 436)
        label(detail, 32, x+32, 693, look.BLUE, limit=436)
        if arrows and i < 2:
            label("→", 52, x+518, 566, look.CREAM, look.BOLD)
    label(footer, 38, 120, 893, look.CREAM)
    path = work / f"{name}.png"
    subprocess.run([*args, f"PNG32:{path}"], check=True)
    return path


def shortcut(work, frame):
    """Point to the actual pinned icon while the sidebar close-up holds still."""
    label = look.text("Factory", 54, work / "factory-label.png", look.BOLD, color=look.CREAM)
    path = work / "factory.png"
    subprocess.run(["magick", frame, "-fill", "none",
                    "-stroke", look.STRIPES[1], "-strokewidth", "4",
                    "-draw", "circle 623,408 668,408 line 668,408 764,408",
                    label, "-geometry", "+790+375", "-composite", f"PNG32:{path}"], check=True)
    return path


def assignment(work, index, task):
    """Identify each chat in the empty space between its message and its input."""
    label = look.text(f"Chat {index}", 40, work / f"chat-{index}.png", look.BOLD, color=look.STRIPES[1])
    job = look.text(task, 68, work / f"job-{index}.png", look.BOLD, color=look.CREAM)
    path = work / f"assignment-{index}.png"
    subprocess.run(["magick", "-size", "1920x1080", "xc:none", "-gravity", "North",
                    label, "-geometry", "+0+412", "-composite",
                    job, "-geometry", "+0+472", "-composite", f"PNG32:{path}"], check=True)
    return path
