/* Drags the pointer from one place to another, in points, as a hand would,
 * for the film's sliders: sheprd's own drag is not in every guest's agent.
 *   drag FROM_X FROM_Y TO_X TO_Y [MILLISECONDS]
 *   drag box X Y WIDTH HEIGHT [MILLISECONDS]      one stroke around a box
 *   drag circle X Y RADIUS_X RADIUS_Y [MILLISECONDS]
 *   drag type TEXT   type a prompt on the guest US keyboard
 *   drag release   lets go of modifier keys a chord sent before left held
 *   cc -O2 -o drag drag.c -framework ApplicationServices */
#include <ApplicationServices/ApplicationServices.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static void post(CGEventSourceRef source, CGEventType type, double x, double y) {
    CGEventRef event = CGEventCreateMouseEvent(source, type, CGPointMake(x, y), kCGMouseButtonLeft);
    if (!event) return;
    CGEventSetFlags(event, 0);
    CGEventPost(kCGHIDEventTap, event);
    CFRelease(event);
}

/* Command, Shift, Option, Control (left and right) and fn. */
static int release(void) {
    static const CGKeyCode keys[] = {55, 54, 56, 60, 58, 61, 59, 62, 63};
    CGEventSourceRef source = CGEventSourceCreate(kCGEventSourceStateHIDSystemState);
    for (size_t i = 0; i < sizeof keys / sizeof *keys; i++) {
        CGEventRef up = CGEventCreateKeyboardEvent(source, keys[i], false);
        if (!up) continue;
        CGEventSetFlags(up, 0);
        CGEventPost(kCGHIDEventTap, up);
        CFRelease(up);
    }
    if (source) CFRelease(source);
    return 0;
}

/* Where a hand drawing around a shape is at `t`, from 0 to 1: a little off,
 * and closing where it began. `a` and `b` are the size, or the radii. */
static CGPoint around(int box, double x, double y, double a, double b, double t) {
    double off = 1.6 * sin(t * 23) + 1.1 * sin(t * 41 + 1);
    if (!box) {
        double angle = -M_PI / 2 + t * 2 * M_PI;
        return CGPointMake(x + cos(angle) * (a + off), y + sin(angle) * (b + off));
    }
    double at = t * 2 * (a + b);
    if (at < a) return CGPointMake(x + at, y + off);
    if (at < a + b) return CGPointMake(x + a + off, y + at - a);
    if (at < 2 * a + b) return CGPointMake(x + 2 * a + b - at, y + b + off);
    return CGPointMake(x + off, y + 2 * (a + b) - at);
}

static int draw(int box, char **argv, int milliseconds) {
    double x = atof(argv[0]), y = atof(argv[1]), a = atof(argv[2]), b = atof(argv[3]);
    int steps = milliseconds / 16;
    CGEventSourceRef source = CGEventSourceCreate(kCGEventSourceStateHIDSystemState);
    CGPoint at = around(box, x, y, a, b, 0);
    post(source, kCGEventMouseMoved, at.x, at.y);
    usleep(120000);
    post(source, kCGEventLeftMouseDown, at.x, at.y);
    for (int i = 1; i <= steps; i++) {
        double t = (double)i / steps;
        at = around(box, x, y, a, b, t * t * (3 - 2 * t));
        post(source, kCGEventLeftMouseDragged, at.x, at.y);
        usleep(16000);
    }
    post(source, kCGEventLeftMouseUp, at.x, at.y);
    if (source) CFRelease(source);
    return 0;
}

/* Send real key pairs in the guest. A trip through the VM CLI for every
 * letter makes the typing stutter, especially while recording. */
static int type_prompt(const char *text) {
    const char *plain = "asdfhgzxcv bqweryt123465=97-80]ou[ip lj'k;\\,/nm. ";
    const char *shift = "ASDFHGZXCV BQWERYT!@#$^%+(&_*)}OU{IP LJ\"K:|<?NM> ";
    CGEventSourceRef source = CGEventSourceCreate(kCGEventSourceStateHIDSystemState);
    if (!source) return 1;
    int status = 0;
    unsigned rhythm = 1;
    for (; *text; text++) {
        const char *key = strchr(plain, *text);
        const char *upper = key ? NULL : strchr(shift, *text);
        if (!key && !upper) { status = 2; break; }
        CGKeyCode code = *text == ' ' ? 49 : key ? key - plain : upper - shift;
        for (int down = 1; down >= 0; down--) {
            CGEventRef event = CGEventCreateKeyboardEvent(source, code, down);
            if (!event) { status = 1; break; }
            CGEventSetFlags(event, upper ? kCGEventFlagMaskShift : 0);
            CGEventPost(kCGHIDEventTap, event);
            CFRelease(event);
            if (down) usleep(12000);
        }
        if (status) break;
        rhythm = rhythm * 33 + (unsigned char)*text;
        unsigned pause = strchr(".,?", *text) ? 105 : *text == ' ' ? 48 : 0;
        usleep((28 + rhythm % 38 + pause) * 1000);
    }
    CFRelease(source);
    return status;
}

int main(int argc, char **argv) {
    if (argc == 3 && strcmp(argv[1], "type") == 0) return type_prompt(argv[2]);
    if (argc == 2 && strcmp(argv[1], "release") == 0) return release();
    if (argc > 5 && (strcmp(argv[1], "box") == 0 || strcmp(argv[1], "circle") == 0))
        return draw(argv[1][0] == 'b', argv + 2, argc > 6 ? atoi(argv[6]) : 1000);
    if (argc < 5) return 2;
    double fx = atof(argv[1]), fy = atof(argv[2]), tx = atof(argv[3]), ty = atof(argv[4]);
    int steps = (argc > 5 ? atoi(argv[5]) : 1200) / 16;
    CGEventSourceRef source = CGEventSourceCreate(kCGEventSourceStateHIDSystemState);
    post(source, kCGEventMouseMoved, fx, fy);
    usleep(150000);
    post(source, kCGEventLeftMouseDown, fx, fy);
    usleep(120000);
    for (int i = 1; i <= steps; i++) {
        double t = (double)i / steps, eased = t * t * (3 - 2 * t);
        post(source, kCGEventLeftMouseDragged, fx + (tx - fx) * eased, fy + (ty - fy) * eased);
        usleep(16000);
    }
    usleep(120000);
    post(source, kCGEventLeftMouseUp, tx, ty);
    if (source) CFRelease(source);
    return 0;
}
