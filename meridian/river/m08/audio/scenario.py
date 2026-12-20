"""Private Linux integration scenario for Tidal Light."""

import asyncio
import hashlib
import json
import os
import struct
import sys
import wave
from array import array
from pathlib import Path

from route import PLAYER, SINK, Route, sink, spawn, stop

OUT = Path("evidence")
MONITOR = "meridian.monitor"


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def period():
    with wave.open("tidal.wav") as wav:
        require((wav.getframerate(), wav.getnchannels(), wav.getsampwidth(),
                 wav.getnframes()) == (8000, 1, 1, 192000), "unexpected M07 WAV")
        return array("h", ((sample - 128) * 256 for sample in wav.readframes(80)))


def match(pcm, cycle):
    # Disregard startup silence and graph phase. Match 20 consecutive cycles.
    samples = array("h", pcm)
    reference = cycle * 20
    for i in range(len(samples) - len(reference) + 1):
        if abs(samples[i] - reference[0]) <= 2 and all(
            abs(a - b) <= 2 for a, b in zip(samples[i:i + len(reference)], reference)
        ):
            return i
    raise RuntimeError("monitor did not deliver Tidal Light")


def event(action, **fields):
    line = json.dumps(dict(action=action, **fields))
    print(line)
    with (OUT / "events.jsonl").open("a") as log:
        print(line, file=log)


async def command(*args):
    child = await spawn(*args, stdout=asyncio.subprocess.PIPE)
    try:
        output, _ = await asyncio.wait_for(child.communicate(), 4)
        require(child.returncode == 0, f"failed: {args}")
        return output
    finally:
        await stop(child)


async def graph():
    return json.loads(await command("pw-dump", "-N"))


def policy_ready(listing):
    # pw-dump 1.6.12 omits empty metadata. pw-cli lists the object itself,
    # even before WirePlumber has a device to select.
    return any(line.split() == [b"metadata.name", b"=", b'"default"']
               for line in listing.splitlines())


async def device():
    await command("pw-cli", "create-node", "adapter",
                  f"{{ factory.name = support.null-audio-sink node.name = {SINK} "
                  "media.class = Audio/Sink object.linger = true "
                  "node.always-process = true audio.position = [ MONO ] "
                  "session.suspend-timeout-seconds = 0 }")
    return sink(await graph())


async def observe(name, playing):
    data = await graph()
    (OUT / f"{name}.json").write_text(json.dumps(data, indent=2))
    names = {}
    for node in data:
        if node["type"] != "PipeWire:Interface:Node":
            continue
        label = node["info"]["props"].get("node.name")
        if label in (SINK, MONITOR, PLAYER):
            require(label not in names, f"duplicate {label}")
            names[label] = node["id"]
    links = {(n["info"]["output-node-id"], n["info"]["input-node-id"])
             for n in data if n["type"] == "PipeWire:Interface:Link"
             and n["info"]["state"] == "active"}
    expected = {(names[SINK], names[MONITOR])}
    if playing:
        expected.add((names[PLAYER], names[SINK]))
    else:
        require(PLAYER not in names, "unrequested playback stream")
    require(links == expected, f"unexpected active links: {links}, expected {expected}")


async def read_au_header(stream):
    # pw-cat 1.6.12 records stdout as streaming AU, encoding 3 (big-endian
    # signed PCM16). Validate the complete header once, before any samples.
    header = await asyncio.wait_for(stream.readexactly(24), 5)
    require(struct.unpack(">4s5I", header) == (b".snd", 24, 0xffffffff, 3, 8000, 1),
            f"unexpected AU header: {header.hex()}")


async def read_pcm(stream, frames):
    samples = array("h", await asyncio.wait_for(stream.readexactly(frames * 2), 5))
    if sys.byteorder == "little":
        samples.byteswap()
    return samples.tobytes()


async def quiet(monitor, name):
    pcm = await read_pcm(monitor.stdout, 2048)
    (OUT / f"{name}.s16").write_bytes(pcm)
    require(not any(pcm), "unexpected audio before Play")
    await observe(name, False)
    event(name, silent_frames=len(pcm) // 2)


async def exercise(route, server, name, restart=False):
    identity = await device()
    event(name, sink_id=identity[0], serial=identity[1])
    monitor = await spawn(
        "pw-cat", "--record", "--target", str(identity[1]), "--rate", "8000",
        "--channels", "1", "--format", "s16", "--properties",
        f"{{ node.name = {MONITOR} stream.capture.sink = true node.dont-reconnect = true "
        "node.dont-fallback = true }", "-", stdout=asyncio.subprocess.PIPE,
    )
    try:
        await read_au_header(monitor.stdout)
        await quiet(monitor, name + "-disconnected")
        await route.connect()
        require(route.identity == identity and route.state == "ready", "wrong connection")
        await quiet(monitor, name + "-ready")
        await route.play()
        pcm = await read_pcm(monitor.stdout, 8000)
        (OUT / f"{name}.s16").write_bytes(pcm)
        await observe(name, True)
        offset = match(pcm, period())
        require(route.state == "playing" and route.player.returncode is None, "early exit")
        event("playing", device=name, matched_frames=1600, offset=offset)
        if restart:
            await stop(server)
            reason = "server stopped"
        else:
            await command("pw-cli", "destroy", str(identity[0]))
            reason = "sink destroyed"
        await asyncio.wait_for(route.lost.wait(), 5)
        require(route.state == "disconnected" and route.player.returncode is not None,
                "old player still running")
        if not restart:
            remaining = await graph()
            require(not any(n["type"] == "PipeWire:Interface:Node"
                            and n["info"]["props"].get("node.name") in (SINK, PLAYER)
                            for n in remaining), "old graph still present")
        event(reason, state=route.state, player_exit=route.player.returncode)
        try:
            await route.play()
        except RuntimeError as error:
            require("fresh, ready" in str(error), str(error))
        else:
            raise RuntimeError("accepted stale Play")
    finally:
        await stop(monitor)
        await route.close()
    return identity


async def session(route, second):
    server = await spawn("pipewire")
    policy = None
    try:
        async with asyncio.timeout(6):
            while not Path("runtime/pipewire-0").is_socket():
                require(server.returncode is None, "pipewire failed")
                await asyncio.sleep(.05)
        policy = await spawn("wireplumber")
        async with asyncio.timeout(8):
            while not policy_ready(await command("pw-cli", "ls", "Metadata")):
                require(policy.returncode is None, "WirePlumber failed")
                await asyncio.sleep(.1)
        event("policy ready", restarted=second)
        if second:
            await exercise(route, server, "restarted")
        else:
            first = await exercise(route, server, "original")
            replacement = await exercise(route, server, "replacement", restart=True)
            require(first[1] != replacement[1], "device serial reused")
    except Exception:
        if server.returncode is None:
            try:
                (OUT / "failure.json").write_text(json.dumps(await graph(), indent=2))
            except Exception as error:
                print("Could not capture failure graph", error)
        raise
    finally:
        await stop(policy)
        await stop(server)


async def main():
    require(os.getuid() != 0 and os.environ["PIPEWIRE_RUNTIME_DIR"] == "/lab/runtime"
            and Path("runtime").resolve() == Path("/lab/runtime")
            and not Path("/dev/snd").exists(), "use run.sh in a disposable lab")
    config = Path.home() / ".config/pipewire/pipewire.conf.d"
    config.mkdir(parents=True)
    (config / "clock.conf").write_text(
        "context.properties = { default.clock.rate = 8000 default.clock.quantum = 256 }\n"
    )
    policy = Path.home() / ".config/wireplumber/wireplumber.conf.d"
    policy.mkdir(parents=True)
    (policy / "virtual-only.conf").write_text("""wireplumber.profiles = {
        main = {
            monitor.alsa = disabled
            monitor.bluez = disabled
            monitor.bluez-midi = disabled
            monitor.v4l2 = disabled
            monitor.libcamera = disabled
        }
    }
    """)
    event("Tidal Light", sha256=hashlib.sha256(Path("tidal.wav").read_bytes()).hexdigest())
    route = Route()
    async with asyncio.timeout(60):
        await session(route, False)
        await session(route, True)
    event("passed")


if __name__ == "__main__":
    asyncio.run(main())
