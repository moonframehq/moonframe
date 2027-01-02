"""Load sampled density and sensitivity measurements. See spectral.py."""
import json
import math

CHANNELS = range(3)
WAVES = range(380, 781, 10)


def dot(a, b):
    return sum(x * y for x, y in zip(a, b))


def normalize(row):
    total = sum(row)
    return [x / total for x in row]


def samples(data, key, channel=None):
    values = data[key]
    if channel is not None:
        values = [row[channel] for row in values]
    known = [(w, v) for w, v in zip(data['wavelengths'], values) if v is not None]
    return [min(known, key=lambda pair: abs(w - pair[0]))[1] for w in WAVES]


class Stock:
    def __init__(self, root, name):
        data = json.loads((root / (name + '.json')).read_text())['data']
        self.response = [normalize([10**v for v in samples(data, 'log_sensitivity', c)])
                         for c in CHANNELS]
        self.dyes = list(zip(*(samples(data, 'channel_density', c) for c in CHANNELS)))
        self.base = samples(data, 'base_density')
        self.curves = data['density_curves']
        assert data['log_exposure'][0] == -3 and data['log_exposure'][-1] == 4

    def density(self, channel, relative):
        x = (math.log10(max(relative, 1e-6)) + 3) * (len(self.curves) - 1) / 7
        x = min(max(x, 0), len(self.curves) - 1)
        i = min(int(x), len(self.curves) - 2)
        return self.curves[i][channel] * (1 - x + i) + self.curves[i+1][channel] * (x - i)

    def transmit(self, exposure):
        densities = [self.density(c, exposure[c]) for c in CHANNELS]
        return [10 ** (-base - dot(densities, dye)) for base, dye in zip(self.base, self.dyes)]
