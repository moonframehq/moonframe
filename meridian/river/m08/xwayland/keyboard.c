// Keep one US keyboard attached across focus changes, including Xwayland startup.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <xkbcommon/xkbcommon.h>
#include "keyboard.h"

static struct wl_seat *seat;
static struct zwp_virtual_keyboard_manager_v1 *manager;

static void global(void *data, struct wl_registry *registry, uint32_t id,
                   const char *name, uint32_t version) {
    const struct wl_interface *iface = &zwp_virtual_keyboard_manager_v1_interface;
    if (strcmp(name, iface->name) == 0)
        manager = wl_registry_bind(registry, id, iface, 1);
    if (strcmp(name, wl_seat_interface.name) == 0 && !seat)
        seat = wl_registry_bind(registry, id, &wl_seat_interface, 1);
}

static void removed(void *data, struct wl_registry *registry, uint32_t id) {}

static int install_map(struct zwp_virtual_keyboard_v1 *keyboard, struct xkb_keymap *map) {
    char *text = xkb_keymap_get_as_string(map, XKB_KEYMAP_FORMAT_TEXT_V1);
    if (!text) return -1;
    size_t size = strlen(text) + 1;
    FILE *file = tmpfile();
    if (!file || fwrite(text, 1, size, file) != size || fflush(file)) return -1;
    rewind(file);
    zwp_virtual_keyboard_v1_keymap(keyboard, WL_KEYBOARD_KEYMAP_FORMAT_XKB_V1,
                                   fileno(file), size);
    fclose(file);
    free(text);
    return 0;
}

static uint32_t keycode(struct xkb_keymap *map, int ch) {
    // The fixture sends only lowercase ASCII and Return, all on level zero.
    xkb_keysym_t wanted = ch == '\n' ? XKB_KEY_Return : (xkb_keysym_t)ch;
    for (xkb_keycode_t k = xkb_keymap_min_keycode(map); k <= xkb_keymap_max_keycode(map); k++) {
        const xkb_keysym_t *symbols;
        if (xkb_keymap_key_get_syms_by_level(map, k, 0, 0, &symbols) == 1 && symbols[0] == wanted)
            return k - 8; // XKB uses evdev codes plus eight.
    }
    return 0;
}

int main(void) {
    struct wl_display *display = wl_display_connect(NULL);
    if (!display) return 1;
    const struct wl_registry_listener listener = {global, removed};
    wl_registry_add_listener(wl_display_get_registry(display), &listener, NULL);
    if (wl_display_roundtrip(display) < 0 || !manager || !seat) return 1;
    struct zwp_virtual_keyboard_v1 *keyboard =
        zwp_virtual_keyboard_manager_v1_create_virtual_keyboard(manager, seat);
    struct xkb_context *context = xkb_context_new(XKB_CONTEXT_NO_FLAGS);
    const struct xkb_rule_names rules = {.layout = "us"};
    if (!context || !keyboard) return 1;
    struct xkb_keymap *map = xkb_keymap_new_from_names(context, &rules, XKB_KEYMAP_COMPILE_NO_FLAGS);
    if (!map || install_map(keyboard, map) || wl_display_roundtrip(display) < 0) return 1;
    fprintf(stderr, "ready us\n");
    int ch;
    while ((ch = getchar()) != EOF) {
        uint32_t code = keycode(map, ch);
        if (!code) return 1;
        struct timespec now;
        clock_gettime(CLOCK_MONOTONIC, &now);
        uint32_t ms = now.tv_sec * 1000 + now.tv_nsec / 1000000;
        fprintf(stderr, "evdev %u\n", code);
        zwp_virtual_keyboard_v1_key(keyboard, ms, code, WL_KEYBOARD_KEY_STATE_PRESSED);
        zwp_virtual_keyboard_v1_key(keyboard, ms, code, WL_KEYBOARD_KEY_STATE_RELEASED);
        if (wl_display_roundtrip(display) < 0) return 1;
    }
    zwp_virtual_keyboard_v1_destroy(keyboard);
    xkb_keymap_unref(map);
    xkb_context_unref(context);
    wl_display_disconnect(display);
    return 0;
}
