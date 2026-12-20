"""Failure cases alongside the live PipeWire scenario."""

import asyncio
import unittest
from array import array

from route import SINK, Route, changes, sink
from scenario import match, period, policy_ready, read_au_header, read_pcm


class Startup(unittest.TestCase):
    def test_policy_before_any_device(self):
        # Reduced from Alpine's pw-cli ls Metadata before adding the sink.
        earlier = b'\tmetadata.name = "sm-settings"\n\tmetadata.name = "default-profile"\n'
        self.assertFalse(policy_ready(earlier))
        self.assertTrue(policy_ready(earlier + b'\tid 37, type PipeWire:Interface:Metadata/3\n'
                                               b' \tmetadata.name = "default"\n'))


class Monitor(unittest.IsolatedAsyncioTestCase):
    async def test_streaming_au(self):
        header = bytes.fromhex("2e736e64 00000018 ffffffff 00000003 00001f40 00000001")
        stream = asyncio.StreamReader()
        stream.feed_data(header + bytes.fromhex("0000 0000 5000 b000"))
        stream.feed_eof()
        await read_au_header(stream)
        self.assertEqual(await read_pcm(stream, 2), bytes(4))
        self.assertEqual(await read_pcm(stream, 2), array("h", [20480, -20480]).tobytes())

    async def test_reject_wrong_channels(self):
        stream = asyncio.StreamReader()
        stream.feed_data(bytes.fromhex("2e736e64 00000018 ffffffff 00000003 00001f40 00000002"))
        stream.feed_eof()
        with self.assertRaises(RuntimeError):
            await read_au_header(stream)


class Recording(unittest.TestCase):
    def test_monitor(self):
        cycle = period()
        self.assertEqual(list(cycle[::20]), [20480, 0, -20480, 0])
        self.assertEqual(match(bytes(50) + (cycle * 20).tobytes(), cycle), 25)
        for pcm in (bytes(4096), (cycle * 19).tobytes(),
                    (array("h", reversed(cycle[:40])) * 50).tobytes()):
            with self.assertRaises(RuntimeError):
                match(pcm, cycle)

    def test_identity(self):
        node = {"id": 6, "type": "PipeWire:Interface:Node", "info": {"props": {
            "node.name": SINK, "media.class": "Audio/Sink", "object.serial": 81,
        }}}
        self.assertEqual(sink([node]), (6, 81))
        for graph in ([], [node, node]):
            with self.assertRaises(RuntimeError):
                sink(graph)


class Loss(unittest.IsolatedAsyncioTestCase):
    async def test_registry(self):
        stream = asyncio.StreamReader()
        stream.feed_data(b'[{"id":4}]\n[{"id":6,"info":null}]')
        stream.feed_eof()
        updates = changes(stream)
        self.assertEqual(await anext(updates), [{"id": 4}])
        self.assertEqual(await anext(updates), [{"id": 6, "info": None}])

    async def test_invalidation(self):
        for remove in (True, False):
            route = Route()
            route.identity = (6, 81)
            route.state = "ready"

            async def updates():
                yield [{"id": 8, "info": None}]
                self.assertEqual(route.state, "ready")
                if remove:
                    yield [{"id": 6, "info": None}]
                    self.fail("continued watching after removal")

            await route._watch(updates())
            self.assertTrue(route.lost.is_set())
            with self.assertRaises(RuntimeError):
                await route.play()
