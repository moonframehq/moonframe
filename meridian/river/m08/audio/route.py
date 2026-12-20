"""One private PipeWire connection. Run on the audio worker, outside UI dispatch."""

import asyncio
import json

SINK = "meridian.tidal"
PLAYER = "meridian.player"


async def spawn(*args, stdout=None):
    return await asyncio.create_subprocess_exec(
        *args, stdin=asyncio.subprocess.DEVNULL, stdout=stdout
    )


async def stop(child):
    if child is None or child.returncode is not None:
        return
    try:
        child.terminate()
        await asyncio.wait_for(child.wait(), 2)
    except TimeoutError:
        child.kill()
        await asyncio.wait_for(child.wait(), 2)
    except ProcessLookupError:
        await asyncio.wait_for(child.wait(), 2)


def sink(graph):
    matches = []
    for node in graph:
        if node["type"] != "PipeWire:Interface:Node":
            continue
        props = node["info"]["props"]
        if props.get("media.class") == "Audio/Sink" and props.get("node.name") == SINK:
            matches.append((node["id"], int(props["object.serial"])))
    if len(matches) != 1:
        raise RuntimeError("missing or ambiguous Meridian sink")
    return matches[0]


async def changes(stream):
    # pw-dump -m writes a snapshot then successive JSON arrays. Bound the
    # unconsumed portion even if a message never finishes.
    decoder = json.JSONDecoder()
    pending = ""
    while chunk := await stream.read(65536):
        pending += chunk.decode("ascii", errors="replace")
        if len(pending) > 2**21:
            raise RuntimeError("oversized PipeWire update")
        while pending := pending.lstrip():
            try:
                batch, end = decoder.raw_decode(pending)
            except json.JSONDecodeError:
                break
            yield batch
            pending = pending[end:]


class Route:
    """Serialized connect/play/close commands. A loss invalidates this connection."""

    def __init__(self):
        self.state = "disconnected"
        self.lost = asyncio.Event()
        self.player = self.registry = self.watcher = None

    async def connect(self):
        if self.watcher is not None:
            raise RuntimeError("close previous connection first")
        self.registry = await spawn("pw-dump", "-m", "-N", stdout=asyncio.subprocess.PIPE)
        try:
            updates = changes(self.registry.stdout)
            self.identity = sink(await asyncio.wait_for(anext(updates), 5))
            self.lost.clear()
            self.state = "ready"
            self.watcher = asyncio.create_task(self._watch(updates))
        except BaseException:
            await self.close()
            raise

    async def _watch(self, updates):
        try:
            async for batch in updates:
                if any(item["id"] == self.identity[0] and item.get("info") is None
                       for item in batch):
                    break
        finally:
            self.state = "disconnected"
            await stop(self.player)
            self.lost.set()

    async def play(self):
        if self.state != "ready":
            raise RuntimeError("Play requires a fresh, ready route")
        self.state = "starting"
        try:
            child = await spawn(
                "pw-cat", "--playback", "--target", str(self.identity[1]),
                "--properties", f"{{ node.name = {PLAYER} node.dont-reconnect = true "
                "node.dont-fallback = true node.dont-move = true }", "tidal.wav",
            )
        except BaseException:
            await self.close()
            raise
        if self.state != "starting":
            await stop(child)
            raise RuntimeError("device lost during Play")
        self.player = child
        self.state = "playing"
        self.finished = asyncio.create_task(self._finished(child))

    async def _finished(self, child):
        await child.wait()
        if self.state == "playing":
            self.state = "stopped"

    async def close(self):
        self.state = "disconnected"
        watcher, self.watcher = self.watcher, None
        try:
            if watcher:
                watcher.cancel()
                try:
                    await watcher
                except asyncio.CancelledError:
                    pass
        finally:
            await asyncio.gather(stop(self.registry), stop(self.player))
            if self.player:
                await self.finished
                self.player = None
