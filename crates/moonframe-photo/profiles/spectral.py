"""Resample Spektrafilm and Kodak measurements for the live development graph."""
import json
import math
from pathlib import Path
import struct
import sys

from build import Stock, dot, normalize

# CIE 1931 2° observer under D65, converted from XYZ to linear sRGB.
MATRIX = [(3.24045, -1.53714, -0.49853), (-0.96927, 1.87601, 0.04156),
          (0.05564, -0.20403, 1.05723)]


def encode(stock, basis, paper=None):
    # Relative layer sensitivity including a 2856 K lamp option. The daylight
    # reference is retained when changing illuminant to leave the colour cast.
    def response(light):
        rows = [[s * l for s, l in zip(layer, basis['ill'][light])] for layer in stock.response]
        return [[dot(row, p) for p in basis['primaries']] for row in rows]

    day = response('D65')
    weights = [sum(row) for row in day]
    layers = [x / w for light in (day, response('T'))
              for row, w in zip(light, weights) for x in row]
    eye = [normalize([dot(m, cmf) * lamp for cmf, lamp in zip(basis['cmf'], basis['ill']['D65'])])
           for m in MATRIX]
    receiver = paper or stock
    if paper:
        grey = stock.transmit([1] * 3)
        light = basis['ill']['enlarger']
        printer = []
        for row in paper.response:
            raw = [s * l for s, l in zip(row, light)]
            printer.append([v / dot(raw, grey) for v in raw])
    else:
        printer = [[0] * 41] * 3

    def patch(level):
        light = stock.transmit([level] * 3)
        if paper:
            light = paper.transmit([dot(row, light) for row in printer])
        return [dot(row, light) for row in eye]

    black, mid, white = [patch(v) for v in (0, 1, (1 / 0.18) ** 0.65)]
    gain = [1 / (w - b) for b, w in zip(black, white)]
    power = [math.log(0.18) / math.log((m - b) * g) for b, m, g in zip(black, mid, gain)]

    def dyes(s):
        return [v for base, row in zip(s.base, s.dyes) for v in (base, *row)]

    def flat(rows):
        return [x for row in rows for x in row]

    return (layers + black + gain + power + flat(stock.curves) + dyes(stock)
            + flat(zip(*printer)) + flat(receiver.curves) + dyes(receiver) + flat(zip(*eye)))


def silver(root, basis):
    data = json.loads((root / 'bw.json').read_text())['films']['trix_400']
    points = data['characteristic']['points']
    wavelengths = data['spectral_sensitivity']['D1_0_above_fog']
    sens = [10**v if v is not None else 0 for v in wavelengths]
    # Neutral silver absorbs across the whole spectrum. Its density is
    # developed on a virtual contrast paper in the common graph.
    stock = Stock.__new__(Stock)
    stock.response = [normalize(sens + [0] * (41 - len(sens)))] * 3
    stock.base = [0.] * 41
    stock.dyes = [[1/3] * 3] * 41
    stock.curves = []
    for step in range(256):
        x = -3 + step * 7 / 255 - 1.55
        y = points[0][1]
        for (lo, a), (hi, b) in zip(points, points[1:]):
            if x <= lo:
                break
            y = a + (b - a) * min(1, (x - lo) / (hi - lo))
        stock.curves.append([y] * 3)
    paper = Stock.__new__(Stock)
    paper.response = [[1/41] * 41] * 3
    paper.base, paper.dyes = stock.base, stock.dyes
    paper.curves = [[2.1 / (1 + math.exp(-4 * (i * 7 / 255 - 3.14)))] * 3 for i in range(256)]
    return encode(stock, basis, paper)


if __name__ == '__main__':
    root = Path(sys.argv[1])
    source = root / 'profiles'
    basis = json.loads((root / 'basis.json').read_text())
    negative = Stock(source, 'kodak_portra_400')
    out = Path(__file__).parent
    for key, values in [
        ('endura', encode(negative, basis, Stock(source, 'kodak_endura_premier'))),
        ('crystal', encode(negative, basis, Stock(source, 'fujifilm_crystal_archive_typeii'))),
        ('chrome', encode(Stock(source, 'fujifilm_velvia_100'), basis)),
        ('silver', silver(root, basis)),
    ]:
        (out / (key + '.f32')).write_bytes(struct.pack('<2137f', *values))
