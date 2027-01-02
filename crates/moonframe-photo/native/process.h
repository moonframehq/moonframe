// The CPU and the Metal kernel share the same film model. Inputs and outputs
// are packed RGB floats, in extended linear sRGB. See profiles/spectral.py.
#ifdef __METAL_VERSION__
#include <metal_stdlib>
using namespace metal;
#define PARAM constant
#define IMAGE device
#else
#include <cmath>
#include <algorithm>
using namespace std;
#define PARAM
#define IMAGE
#endif

struct Settings {
    unsigned width, rows, first, stride, x0, y0, seed, kind;
    float ev, push, contrast, grain, tungsten, diffusion, halo, radius, scale;
};

struct Profile {
    float layers[18], black[3], gain[3], power[3];
    float film[768], dyes[164], printer[123], paper[768], inks[164], eye[123];
};

inline float curve(PARAM const float *table, int c, float value) {
    float x = min(254.99999f, max(0.f, (value + 3.f) * (255.f / 7.f)));
    int i = int(x);
    return table[i*3+c] + (x-i) * (table[i*3+3+c]-table[i*3+c]);
}

inline float transmit(PARAM const float *d, float a, float b, float c) {
    return exp2(-3.321928095f * (d[0] + d[1]*a + d[2]*b + d[3]*c));
}

inline float random_at(unsigned x) {
    x ^= x >> 16;
    x *= 0x7feb352du;
    x ^= x >> 15;
    x *= 0x846ca68bu;
    x ^= x >> 16;
    return float(x & 65535u) / 65535.f - 0.5f;
}

inline void develop(IMAGE const float *input, IMAGE float *out,
                    PARAM const Settings &s, PARAM const Profile &p, unsigned pos) {
    const unsigned x = pos % s.width, y = pos / s.width + s.first;
    const unsigned index = y*s.stride+x+s.x0;
    // A two-radius halo around each pixel. Tile inputs include both margins.
    float scene[3];
    for (int c=0; c<3; ++c) {
        float light = input[index*3+c];
        if (s.diffusion > 0.f || s.halo > 0.f) {
            float surround = 0.f;
            for (int j=-2; j<=2; ++j) {
                for (int i=-2; i<=2; ++i) {
                    int xx = min(int(s.stride)-1, max(0,int(x+s.x0)+int(round(float(i)*s.radius))));
                    int yy = min(int(s.rows)-1, max(0,int(y)+int(round(float(j)*s.radius))));
                    float weight = float((3-abs(i))*(3-abs(j))) / 81.f;
                    surround += input[(yy*s.stride+xx)*3+c]*weight;
                }
            }
            light += (surround-light)*s.diffusion;
            light += max(0.f,surround-0.27f)*s.halo*(c==0 ? 1.f : c==1 ? 0.19f : 0.04f);
        }
        scene[c] = max(0.f,light) * s.ev;
    }
    unsigned key = (s.x0 + x)*1973u ^ (s.y0+y)*9277u ^ s.seed;
    float density[3];
    float mean = 0.f;
    for (int c=0; c<3; ++c) {
        float light = 0.f;
        for (int k=0; k<3; ++k) {
            int i = c*3+k;
            light += scene[k]*(p.layers[i]+s.tungsten*(p.layers[i+9]-p.layers[i]));
        }
        // Compress display-referred contrast before exposing the emulsion.
        float logE = 0.65f * log10(max(1.e-6f, light/0.18f));
        density[c] = curve(p.film,c,logE*(1.f+0.075f*s.push)+0.12f*s.push);
        mean += density[c]/3.f;
    }
    // Interlayer inhibition and correlated granularity in dye density.
    const float common = random_at(key)+random_at(key+1u)+random_at(key+2u);
    for (int c=0; c<3; ++c) {
        float d = density[c];
        float noise = common + (s.kind==2 ? 0.f : random_at(key+unsigned(c)+3u)*0.46f);
        density[c] = max(0.f, d + (d-mean)*0.045f + noise*s.grain*sqrt(max(0.f,d))*exp2(-d*0.6f));
    }
    if (s.kind != 1) {
        float exposure[3] = {0.f,0.f,0.f};
        for (int w=0; w<41; ++w) {
            float t = transmit(p.dyes+4*w,density[0],density[1],density[2]);
            for (int c=0; c<3; ++c) exposure[c] += t*p.printer[3*w+c];
        }
        for (int c=0; c<3; ++c)
            density[c] = curve(p.paper,c,log10(max(1.e-8f,exposure[c])));
    }
    float rgb[3] = {0.f,0.f,0.f};
    for (int w=0; w<41; ++w) {
        float t = transmit(p.inks+4*w,density[0],density[1],density[2]);
        for (int c=0; c<3; ++c) rgb[c] += t*p.eye[3*w+c];
    }
    for (int c=0; c<3; ++c) {
        float v = pow(max(0.f,(rgb[c]-p.black[c])*p.gain[c]), p.power[c]);
        rgb[c] = 0.18f*pow(v/0.18f,s.contrast);
    }
    float luma = rgb[0]*0.2126f + rgb[1]*0.7152f + rgb[2]*0.0722f;
    for (int c=0; c<3; ++c) out[pos*3+c] = s.kind==2 ? luma : rgb[c];
}
