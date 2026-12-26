/*
 * ah_touchd.c — AndroidHub Open-Source Virtual Touchscreen & Hardware Keys Daemon
 *
 * Creates genuine Linux kernel Multi-Touch Protocol B (/dev/uinput) devices:
 *   1. "sec_touchscreen" (or "fts_ts" on Xiaomi/POCO) with INPUT_PROP_DIRECT,
 *      ABS_MT_SLOT (0..9), ABS_MT_POSITION_X/Y (0..4095),
 *      ABS_MT_TOUCH_MAJOR/MINOR (0..255), ABS_MT_PRESSURE (0..255),
 *      ABS_MT_TRACKING_ID (0..65535), BTN_TOUCH.
 *   2. "gpio_keys" for instant hardware Back / Home / Recents / Volume / Power.
 *   3. "Keyboard K380" full physical keyboard (A-Z, 0-9, Numpad, symbols, modifiers, arrows).
 *
 * Reads ultra-low-latency line commands from QEMU virtio-serial port "ah.touch":
 *   D <slot> <x> <y> <pressure> <major> <minor>  - Finger down
 *   M <slot> <x> <y> <pressure> <major> <minor>  - Finger move
 *   U <slot>                                     - Finger up
 *   S <x1> <y1> <x2> <y2> <dur_ms>               - 120Hz human Bezier swipe/flick
 *   T <x> <y> <hold_ms>                          - Human micro-roll tap
 *   P <cx> <cy> <r1> <r2> <dur_ms>               - True 2-finger pinch
 *   K <keycode>                                  - Hardware key tap (gpio_keys)
 *   KD <keycode>                                 - Physical keyboard key down (Keyboard K380)
 *   KU <keycode>                                 - Physical keyboard key up (Keyboard K380)
 *   KR                                           - Release all held keyboard keys
 *   R                                            - Release all active fingers & keys
 */

#define _GNU_SOURCE
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/input.h>
#include <linux/uinput.h>
#include <math.h>
#include <poll.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <sys/system_properties.h>
#include <time.h>
#include <unistd.h>

#define MAX_SLOTS 10
#define ABS_MAX_COORD 4095
#define AID_INPUT 1004

static volatile sig_atomic_t g_stop = 0;

typedef struct {
    int active;
    int tracking_id;
    int x;
    int y;
    int pressure;
    int major;
    int minor;
} SlotState;

static SlotState g_slots[MAX_SLOTS];
static uint8_t g_keys_down[256];
static int g_next_tid = 100;
static uint32_t g_rng_state = 0x5A17C3D9u;

static void on_signal(int sig) {
    (void)sig;
    g_stop = 1;
}

static uint32_t xorshift32(void) {
    uint32_t x = g_rng_state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    g_rng_state = x ? x : 0x9E3779B9u;
    return g_rng_state;
}

static double rand_unit(void) {
    return (double)(xorshift32() & 0xFFFFu) / 65535.0;
}

static double rand_range(double lo, double hi) {
    return lo + (hi - lo) * rand_unit();
}

static int clamp_int(int v, int lo, int hi) {
    if (v < lo) return lo;
    if (v > hi) return hi;
    return v;
}

static void sleep_us(long us) {
    if (us <= 0) return;
    struct timespec ts;
    ts.tv_sec = us / 1000000L;
    ts.tv_nsec = (us % 1000000L) * 1000L;
    nanosleep(&ts, NULL);
}

static void emit_ev(int fd, uint16_t type, uint16_t code, int32_t value) {
    struct input_event ev;
    memset(&ev, 0, sizeof(ev));
    ev.type = type;
    ev.code = code;
    ev.value = value;
    ssize_t r = write(fd, &ev, sizeof(ev));
    (void)r;
}

static void emit_sync(int fd) {
    emit_ev(fd, EV_SYN, SYN_REPORT, 0);
}

static int active_slot_count(void) {
    int c = 0;
    for (int i = 0; i < MAX_SLOTS; i++) {
        if (g_slots[i].active) c++;
    }
    return c;
}

static int is_virtual_qemu_input(const char *ev_name) {
    char np[192];
    snprintf(np, sizeof(np), "/sys/class/input/%s/device/name", ev_name);
    FILE *f = fopen(np, "r");
    if (!f) return 0;
    char buf[128] = {0};
    int hide = 0;
    if (fgets(buf, sizeof(buf), f)) {
        if (strstr(buf, "QEMU") != NULL ||
            strstr(buf, "Virtio") != NULL ||
            strstr(buf, "Power Button") != NULL) {
            hide = 1;
        }
    }
    fclose(f);
    return hide;
}

/* Ensure /dev/input/eventN exists for real/uinput devices while hiding synthetic QEMU virtio nodes. */
static void sync_dev_input_nodes(void) {
    mkdir("/dev/input", 0755);
    DIR *dir = opendir("/sys/class/input");
    if (!dir) return;
    struct dirent *de;
    while ((de = readdir(dir)) != NULL) {
        if (strncmp(de->d_name, "event", 5) != 0) continue;
        char dev_path[128];
        snprintf(dev_path, sizeof(dev_path), "/dev/input/%s", de->d_name);
        if (is_virtual_qemu_input(de->d_name)) {
            unlink(dev_path);
            continue;
        }
        struct stat st;
        if (stat(dev_path, &st) == 0) {
            chmod(dev_path, 0660);
            chown(dev_path, 0, AID_INPUT);
            continue;
        }
        char sys_dev[192];
        snprintf(sys_dev, sizeof(sys_dev), "/sys/class/input/%s/dev", de->d_name);
        FILE *f = fopen(sys_dev, "r");
        if (!f) continue;
        unsigned int maj = 0, min = 0;
        if (fscanf(f, "%u:%u", &maj, &min) == 2 && maj > 0) {
            if (mknod(dev_path, S_IFCHR | 0660, makedev(maj, min)) == 0) {
                chmod(dev_path, 0660);
                chown(dev_path, 0, AID_INPUT);
            }
        }
        fclose(f);
    }
    closedir(dir);
}

static void setup_abs_axis(int fd, uint16_t code, int32_t min_v, int32_t max_v) {
    ioctl(fd, UI_SET_ABSBIT, code);
    struct uinput_abs_setup abs_setup;
    memset(&abs_setup, 0, sizeof(abs_setup));
    abs_setup.code = code;
    abs_setup.absinfo.minimum = min_v;
    abs_setup.absinfo.maximum = max_v;
    abs_setup.absinfo.fuzz = 0;
    abs_setup.absinfo.flat = 0;
    abs_setup.absinfo.resolution = 0;
    ioctl(fd, UI_ABS_SETUP, &abs_setup);
}

static int create_touch_uinput(void) {
    int fd = open("/dev/uinput", O_WRONLY | O_NONBLOCK);
    if (fd < 0) return -1;

    ioctl(fd, UI_SET_EVBIT, EV_SYN);
    ioctl(fd, UI_SET_EVBIT, EV_KEY);
    ioctl(fd, UI_SET_EVBIT, EV_ABS);
    ioctl(fd, UI_SET_KEYBIT, BTN_TOUCH);
    ioctl(fd, UI_SET_PROPBIT, INPUT_PROP_DIRECT);

    setup_abs_axis(fd, ABS_MT_SLOT, 0, MAX_SLOTS - 1);
    setup_abs_axis(fd, ABS_MT_TRACKING_ID, 0, 65535);
    setup_abs_axis(fd, ABS_MT_POSITION_X, 0, ABS_MAX_COORD);
    setup_abs_axis(fd, ABS_MT_POSITION_Y, 0, ABS_MAX_COORD);
    setup_abs_axis(fd, ABS_MT_TOUCH_MAJOR, 0, 255);
    setup_abs_axis(fd, ABS_MT_TOUCH_MINOR, 0, 255);
    setup_abs_axis(fd, ABS_MT_PRESSURE, 0, 255);

    char mfg[PROP_VALUE_MAX] = {0};
    __system_property_get("ro.product.manufacturer", mfg);
    const char *dev_name = "sec_touchscreen";
    if (strstr(mfg, "Xiaomi") != NULL || strstr(mfg, "xiaomi") != NULL ||
        strstr(mfg, "POCO") != NULL) {
        dev_name = "fts_ts";
    }

    struct uinput_setup usetup;
    memset(&usetup, 0, sizeof(usetup));
    usetup.id.bustype = BUS_I2C;
    usetup.id.vendor = 0x0000;
    usetup.id.product = 0x0000;
    usetup.id.version = 0x0000;
    strncpy(usetup.name, dev_name, UINPUT_MAX_NAME_SIZE - 1);

    if (ioctl(fd, UI_DEV_SETUP, &usetup) < 0 || ioctl(fd, UI_DEV_CREATE) < 0) {
        close(fd);
        return -1;
    }
    sleep_us(40000);
    sync_dev_input_nodes();
    return fd;
}

static int create_keys_uinput(void) {
    int fd = open("/dev/uinput", O_WRONLY | O_NONBLOCK);
    if (fd < 0) return -1;

    ioctl(fd, UI_SET_EVBIT, EV_SYN);
    ioctl(fd, UI_SET_EVBIT, EV_KEY);
    static const int keys[] = {
        KEY_BACK, KEY_HOME, KEY_HOMEPAGE, KEY_APPSELECT,
        KEY_MENU, KEY_VOLUMEUP, KEY_VOLUMEDOWN, KEY_POWER
    };
    for (size_t i = 0; i < sizeof(keys) / sizeof(keys[0]); i++) {
        ioctl(fd, UI_SET_KEYBIT, keys[i]);
    }

    struct uinput_setup usetup;
    memset(&usetup, 0, sizeof(usetup));
    usetup.id.bustype = BUS_HOST;
    usetup.id.vendor = 0x0001;
    usetup.id.product = 0x0001;
    usetup.id.version = 0x0100;
    strncpy(usetup.name, "gpio_keys", UINPUT_MAX_NAME_SIZE - 1);

    if (ioctl(fd, UI_DEV_SETUP, &usetup) < 0 || ioctl(fd, UI_DEV_CREATE) < 0) {
        close(fd);
        return -1;
    }
    sleep_us(25000);
    sync_dev_input_nodes();
    return fd;
}

static int create_keyboard_uinput(void) {
    int fd = open("/dev/uinput", O_WRONLY | O_NONBLOCK);
    if (fd < 0) return -1;

    ioctl(fd, UI_SET_EVBIT, EV_SYN);
    ioctl(fd, UI_SET_EVBIT, EV_KEY);
    /* Register standard full PC keyboard keys (matching Keyboard K380 layout) */
    for (int k = KEY_ESC; k <= KEY_KPDOT; k++) {
        ioctl(fd, UI_SET_KEYBIT, k);
    }
    static const int extra_keys[] = {
        KEY_F11, KEY_F12, KEY_KPENTER, KEY_RIGHTCTRL, KEY_KPSLASH, KEY_SYSRQ,
        KEY_RIGHTALT, KEY_HOME, KEY_UP, KEY_PAGEUP, KEY_LEFT, KEY_RIGHT,
        KEY_END, KEY_DOWN, KEY_PAGEDOWN, KEY_INSERT, KEY_DELETE,
        KEY_MUTE, KEY_VOLUMEDOWN, KEY_VOLUMEUP, KEY_POWER, KEY_KPEQUAL,
        KEY_LEFTMETA, KEY_RIGHTMETA, KEY_COMPOSE
    };
    for (size_t i = 0; i < sizeof(extra_keys) / sizeof(extra_keys[0]); i++) {
        ioctl(fd, UI_SET_KEYBIT, extra_keys[i]);
    }

    struct uinput_setup usetup;
    memset(&usetup, 0, sizeof(usetup));
    usetup.id.bustype = BUS_BLUETOOTH;
    usetup.id.vendor = 0x046d;
    usetup.id.product = 0xb342;
    usetup.id.version = 0x0001;
    strncpy(usetup.name, "Keyboard K380", UINPUT_MAX_NAME_SIZE - 1);

    if (ioctl(fd, UI_DEV_SETUP, &usetup) < 0 || ioctl(fd, UI_DEV_CREATE) < 0) {
        close(fd);
        return -1;
    }
    sleep_us(30000);
    sync_dev_input_nodes();
    return fd;
}

static void kbd_key_state(int kbd_fd, int code, int down) {
    if (kbd_fd < 0 || code <= 0 || code >= 256) return;
    emit_ev(kbd_fd, EV_KEY, (uint16_t)code, down ? 1 : 0);
    emit_sync(kbd_fd);
    g_keys_down[code] = down ? 1 : 0;
}

static void release_all_keys(int kbd_fd) {
    if (kbd_fd < 0) return;
    int any = 0;
    for (int k = 1; k < 256; k++) {
        if (g_keys_down[k]) {
            emit_ev(kbd_fd, EV_KEY, (uint16_t)k, 0);
            g_keys_down[k] = 0;
            any = 1;
        }
    }
    if (any) emit_sync(kbd_fd);
}

static void slot_down(int tfd, int slot, int x, int y, int pressure, int major, int minor, int ramp) {
    if (slot < 0 || slot >= MAX_SLOTS) return;
    x = clamp_int(x, 0, ABS_MAX_COORD);
    y = clamp_int(y, 0, ABS_MAX_COORD);
    pressure = clamp_int(pressure, 1, 255);
    major = clamp_int(major, 1, 255);
    minor = clamp_int(minor, 1, 255);

    int was_any = active_slot_count() > 0;
    if (g_slots[slot].active) {
        /* Already down: treat as smooth move */
        emit_ev(tfd, EV_ABS, ABS_MT_SLOT, slot);
        emit_ev(tfd, EV_ABS, ABS_MT_POSITION_X, x);
        emit_ev(tfd, EV_ABS, ABS_MT_POSITION_Y, y);
        emit_ev(tfd, EV_ABS, ABS_MT_TOUCH_MAJOR, major);
        emit_ev(tfd, EV_ABS, ABS_MT_TOUCH_MINOR, minor);
        emit_ev(tfd, EV_ABS, ABS_MT_PRESSURE, pressure);
        emit_sync(tfd);
        g_slots[slot].x = x;
        g_slots[slot].y = y;
        g_slots[slot].pressure = pressure;
        g_slots[slot].major = major;
        g_slots[slot].minor = minor;
        return;
    }

    int tid = g_next_tid++;
    if (g_next_tid > 65000) g_next_tid = 100;

    int init_p = ramp ? clamp_int((pressure * 62) / 100, 12, 255) : pressure;
    int init_maj = ramp ? clamp_int((major * 78) / 100, 8, 255) : major;
    int init_min = ramp ? clamp_int((minor * 78) / 100, 6, 255) : minor;

    emit_ev(tfd, EV_ABS, ABS_MT_SLOT, slot);
    emit_ev(tfd, EV_ABS, ABS_MT_TRACKING_ID, tid);
    emit_ev(tfd, EV_ABS, ABS_MT_POSITION_X, x);
    emit_ev(tfd, EV_ABS, ABS_MT_POSITION_Y, y);
    emit_ev(tfd, EV_ABS, ABS_MT_TOUCH_MAJOR, init_maj);
    emit_ev(tfd, EV_ABS, ABS_MT_TOUCH_MINOR, init_min);
    emit_ev(tfd, EV_ABS, ABS_MT_PRESSURE, init_p);
    if (!was_any) {
        emit_ev(tfd, EV_KEY, BTN_TOUCH, 1);
    }
    emit_sync(tfd);

    if (ramp) {
        sleep_us(3500);
        emit_ev(tfd, EV_ABS, ABS_MT_SLOT, slot);
        emit_ev(tfd, EV_ABS, ABS_MT_TOUCH_MAJOR, major);
        emit_ev(tfd, EV_ABS, ABS_MT_TOUCH_MINOR, minor);
        emit_ev(tfd, EV_ABS, ABS_MT_PRESSURE, pressure);
        emit_sync(tfd);
    }

    g_slots[slot].active = 1;
    g_slots[slot].tracking_id = tid;
    g_slots[slot].x = x;
    g_slots[slot].y = y;
    g_slots[slot].pressure = pressure;
    g_slots[slot].major = major;
    g_slots[slot].minor = minor;
}

static void slot_move(int tfd, int slot, int x, int y, int pressure, int major, int minor) {
    if (slot < 0 || slot >= MAX_SLOTS) return;
    if (!g_slots[slot].active) {
        slot_down(tfd, slot, x, y, pressure, major, minor, 0);
        return;
    }
    x = clamp_int(x, 0, ABS_MAX_COORD);
    y = clamp_int(y, 0, ABS_MAX_COORD);
    pressure = clamp_int(pressure, 1, 255);
    major = clamp_int(major, 1, 255);
    minor = clamp_int(minor, 1, 255);

    emit_ev(tfd, EV_ABS, ABS_MT_SLOT, slot);
    emit_ev(tfd, EV_ABS, ABS_MT_POSITION_X, x);
    emit_ev(tfd, EV_ABS, ABS_MT_POSITION_Y, y);
    emit_ev(tfd, EV_ABS, ABS_MT_TOUCH_MAJOR, major);
    emit_ev(tfd, EV_ABS, ABS_MT_TOUCH_MINOR, minor);
    emit_ev(tfd, EV_ABS, ABS_MT_PRESSURE, pressure);
    emit_sync(tfd);

    g_slots[slot].x = x;
    g_slots[slot].y = y;
    g_slots[slot].pressure = pressure;
    g_slots[slot].major = major;
    g_slots[slot].minor = minor;
}

static void slot_up(int tfd, int slot, int taper) {
    if (slot < 0 || slot >= MAX_SLOTS || !g_slots[slot].active) return;

    if (taper) {
        int tp = clamp_int((g_slots[slot].pressure * 40) / 100, 8, 255);
        int tmaj = clamp_int((g_slots[slot].major * 70) / 100, 6, 255);
        emit_ev(tfd, EV_ABS, ABS_MT_SLOT, slot);
        emit_ev(tfd, EV_ABS, ABS_MT_TOUCH_MAJOR, tmaj);
        emit_ev(tfd, EV_ABS, ABS_MT_PRESSURE, tp);
        emit_sync(tfd);
        sleep_us(2500);
    }

    g_slots[slot].active = 0;
    g_slots[slot].tracking_id = -1;
    int any_left = active_slot_count() > 0;

    emit_ev(tfd, EV_ABS, ABS_MT_SLOT, slot);
    emit_ev(tfd, EV_ABS, ABS_MT_TRACKING_ID, -1);
    if (!any_left) {
        emit_ev(tfd, EV_KEY, BTN_TOUCH, 0);
    }
    emit_sync(tfd);
}

static void release_all_slots(int tfd) {
    for (int i = 0; i < MAX_SLOTS; i++) {
        if (g_slots[i].active) {
            slot_up(tfd, i, 0);
        }
    }
}

static double smoothstep(double t) {
    if (t <= 0.0) return 0.0;
    if (t >= 1.0) return 1.0;
    return t * t * (3.0 - 2.0 * t);
}

static int64_t monotonic_us(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (int64_t)ts.tv_sec * 1000000LL + (int64_t)(ts.tv_nsec / 1000L);
}

typedef struct {
    int active;
    int64_t start_us;
    int64_t dur_us;
    int64_t last_step_us;
    double p0x, p0y, p1x, p1y, p2x, p2y, p3x, p3y;
    int peak_p;
    int base_maj;
    int base_min;
    int flick_profile;
} SwipeAnim;

static SwipeAnim g_anim;

static void cancel_swipe_anim(int tfd) {
    if (g_anim.active) {
        g_anim.active = 0;
        slot_up(tfd, 0, 0);
    }
}

/* Starts a non-blocking 160Hz cubic-Bezier thumb swipe/scroll driven inside the main poll() loop. */
static void start_swipe_anim(int tfd, int x1, int y1, int x2, int y2, int dur_ms, int flick_profile) {
    cancel_swipe_anim(tfd);
    release_all_slots(tfd);
    dur_ms = clamp_int(dur_ms, 55, 3500);

    double dx = (double)(x2 - x1);
    double dy = (double)(y2 - y1);
    double dist = sqrt(dx * dx + dy * dy);
    if (dist < 1.0) dist = 1.0;
    double nx = -dy / dist;
    double ny = dx / dist;
    double arc = dist * rand_range(0.025, 0.085);
    if (arc < 8.0) arc = 8.0;
    if (arc > 140.0) arc = 140.0;
    if (xorshift32() & 1u) arc = -arc;

    g_anim.p0x = clamp_int(x1 + (int)rand_range(-4.0, 4.0), 0, ABS_MAX_COORD);
    g_anim.p0y = clamp_int(y1 + (int)rand_range(-4.0, 4.0), 0, ABS_MAX_COORD);
    g_anim.p3x = clamp_int(x2 + (int)rand_range(-5.0, 5.0), 0, ABS_MAX_COORD);
    g_anim.p3y = clamp_int(y2 + (int)rand_range(-5.0, 5.0), 0, ABS_MAX_COORD);
    g_anim.p1x = g_anim.p0x + dx * rand_range(0.24, 0.36) + nx * arc;
    g_anim.p1y = g_anim.p0y + dy * rand_range(0.24, 0.36) + ny * arc;
    g_anim.p2x = g_anim.p0x + dx * rand_range(0.64, 0.78) + nx * arc * 0.6;
    g_anim.p2y = g_anim.p0y + dy * rand_range(0.64, 0.78) + ny * arc * 0.6;
    g_anim.peak_p = (int)rand_range(86.0, 124.0);
    g_anim.base_maj = (int)rand_range(30.0, 40.0);
    g_anim.base_min = g_anim.base_maj - (int)rand_range(5.0, 9.0);
    g_anim.flick_profile = flick_profile;
    g_anim.start_us = monotonic_us();
    g_anim.dur_us = (int64_t)dur_ms * 1000LL;
    g_anim.last_step_us = g_anim.start_us;
    g_anim.active = 1;

    int p0 = clamp_int((g_anim.peak_p * 65) / 100, 32, 220);
    slot_down(tfd, 0, (int)lround(g_anim.p0x), (int)lround(g_anim.p0y),
              p0, g_anim.base_maj - 4, g_anim.base_min - 3, 0);
}

static void tick_swipe_anim(int tfd) {
    if (!g_anim.active) return;
    int64_t now = monotonic_us();
    if (now - g_anim.last_step_us < 5500) return;
    g_anim.last_step_us = now;

    double raw_t = (double)(now - g_anim.start_us) / (double)g_anim.dur_us;
    int done = raw_t >= 1.0;
    if (raw_t > 1.0) raw_t = 1.0;
    if (raw_t < 0.0) raw_t = 0.0;

    /* Flick profile keeps strong launch-to-release velocity for silky Android VelocityTracker inertia. */
    double t = g_anim.flick_profile
        ? (0.28 * raw_t + 0.72 * (1.0 - (1.0 - raw_t) * (1.0 - raw_t)))
        : smoothstep(raw_t);
    double u = 1.0 - t;
    double bx = u*u*u*g_anim.p0x + 3*u*u*t*g_anim.p1x + 3*u*t*t*g_anim.p2x + t*t*t*g_anim.p3x;
    double by = u*u*u*g_anim.p0y + 3*u*u*t*g_anim.p1y + 3*u*t*t*g_anim.p2y + t*t*t*g_anim.p3y;
    if (!done) {
        bx += rand_range(-1.8, 1.8);
        by += rand_range(-1.8, 1.8);
    }
    double bell = sin(3.14159265 * raw_t);
    if (bell < 0.35) bell = 0.35;
    int press = clamp_int((int)(g_anim.peak_p * bell), 30, 235);
    int maj = clamp_int((int)(g_anim.base_maj * (0.84 + 0.24 * bell)), 14, 180);
    int minv = clamp_int((int)(g_anim.base_min * (0.84 + 0.24 * bell)), 10, 160);

    slot_move(tfd, 0, (int)lround(bx), (int)lround(by), press, maj, minv);
    if (done) {
        g_anim.active = 0;
        /* Lift immediately without stationary brake so Android VelocityTracker keeps full fling velocity! */
        slot_up(tfd, 0, 0);
    }
}

/* Native 120Hz human Bezier thumb flick / swipe (non-blocking) */
static void do_human_swipe(int tfd, int x1, int y1, int x2, int y2, int dur_ms) {
    start_swipe_anim(tfd, x1, y1, x2, y2, dur_ms, 1);
}

static void do_human_tap(int tfd, int x, int y, int hold_ms) {
    release_all_slots(tfd);
    hold_ms = clamp_int(hold_ms, 35, 5000);
    int x1 = clamp_int(x + (int)rand_range(-6.0, 6.0), 0, ABS_MAX_COORD);
    int y1 = clamp_int(y + (int)rand_range(-6.0, 6.0), 0, ABS_MAX_COORD);
    int maj = (int)rand_range(28.0, 42.0);
    int minv = maj - (int)rand_range(4.0, 9.0);
    int p1 = (int)rand_range(62.0, 92.0);
    int p2 = (int)rand_range(95.0, 132.0);

    slot_down(tfd, 0, x1, y1, p1, maj, minv, 1);
    if (hold_ms > 200) {
        /* Long press: gentle natural finger micro-drift while holding */
        int ticks = clamp_int(hold_ms / 85, 3, 45);
        long dt = ((long)hold_ms * 1000L) / ticks;
        for (int i = 0; i < ticks; i++) {
            sleep_us(dt);
            int mx = clamp_int(x1 + (int)rand_range(-3.0, 3.0), 0, ABS_MAX_COORD);
            int my = clamp_int(y1 + (int)rand_range(-3.0, 3.0), 0, ABS_MAX_COORD);
            int mp = clamp_int(p2 + (int)rand_range(-8.0, 8.0), 40, 220);
            slot_move(tfd, 0, mx, my, mp, maj + 2, minv + 1);
        }
    } else {
        sleep_us((long)hold_ms * 550L);
        int x2 = clamp_int(x1 + (int)rand_range(-3.0, 3.0), 0, ABS_MAX_COORD);
        int y2 = clamp_int(y1 + (int)rand_range(-3.0, 3.0), 0, ABS_MAX_COORD);
        slot_move(tfd, 0, x2, y2, p2, maj + 3, minv + 2);
        sleep_us((long)hold_ms * 450L);
    }
    slot_up(tfd, 0, 1);
}

static void do_human_pinch(int tfd, int cx, int cy, int r1, int r2, int dur_ms) {
    release_all_slots(tfd);
    dur_ms = clamp_int(dur_ms, 120, 2500);
    int steps = clamp_int(dur_ms / 12, 10, 80);
    long dt = ((long)dur_ms * 1000L) / steps;

    for (int i = 0; i <= steps; i++) {
        double t = smoothstep((double)i / (double)steps);
        double half = (double)r1 + ((double)(r2 - r1)) * t;
        int x0 = clamp_int((int)lround(cx - half * 0.707), 0, ABS_MAX_COORD);
        int y0 = clamp_int((int)lround(cy - half * 0.707), 0, ABS_MAX_COORD);
        int x1 = clamp_int((int)lround(cx + half * 0.707), 0, ABS_MAX_COORD);
        int y1 = clamp_int((int)lround(cy + half * 0.707), 0, ABS_MAX_COORD);
        if (i == 0) {
            slot_down(tfd, 0, x0, y0, 92, 34, 26, 0);
            slot_down(tfd, 1, x1, y1, 88, 32, 25, 0);
        } else {
            slot_move(tfd, 0, x0, y0, 96, 35, 27);
            slot_move(tfd, 1, x1, y1, 92, 33, 26);
        }
        if (i < steps) sleep_us(dt);
    }
    slot_up(tfd, 0, 1);
    slot_up(tfd, 1, 1);
}

static void do_key_tap(int kfd, int code) {
    if (kfd < 0 || code <= 0 || code > KEY_MAX) return;
    emit_ev(kfd, EV_KEY, (uint16_t)code, 1);
    emit_sync(kfd);
    sleep_us(28000);
    emit_ev(kfd, EV_KEY, (uint16_t)code, 0);
    emit_sync(kfd);
}

static void handle_line(int tfd, int kfd, int kbd_fd, const char *line) {
    int a = 0, b = 0, c = 0, d = 0, e = 0, f = 0;
    if (line[0] == 'D' && line[1] == ' ') {
        cancel_swipe_anim(tfd);
        int n = sscanf(line + 2, "%d %d %d %d %d %d", &a, &b, &c, &d, &e, &f);
        if (n >= 3) {
            if (n < 4) d = 88;
            if (n < 5) e = 34;
            if (n < 6) f = 26;
            /* Zero-latency interactive touchdown (no blocking ramp sleep!) */
            slot_down(tfd, a, b, c, d, e, f, 0);
        }
    } else if (line[0] == 'M' && line[1] == ' ') {
        int n = sscanf(line + 2, "%d %d %d %d %d %d", &a, &b, &c, &d, &e, &f);
        if (n >= 3) {
            if (n < 4) d = 92;
            if (n < 5) e = 34;
            if (n < 6) f = 26;
            slot_move(tfd, a, b, c, d, e, f);
        }
    } else if (line[0] == 'U' && line[1] == ' ') {
        int n = sscanf(line + 2, "%d %d", &a, &b);
        if (n >= 1) {
            /* Default taper=0 preserves full VelocityTracker fling inertia on mouse swipes! */
            int taper = (n >= 2) ? (b != 0) : 0;
            slot_up(tfd, a, taper);
        }
    } else if (line[0] == 'S' && line[1] == ' ') {
        int n = sscanf(line + 2, "%d %d %d %d %d", &a, &b, &c, &d, &e);
        if (n >= 4) {
            if (n < 5) e = 175;
            do_human_swipe(tfd, a, b, c, d, e);
        }
    } else if (line[0] == 'W' && line[1] == ' ') {
        /* Smooth proportional mouse-wheel thumb scroll: W <x> <y> <dy> <dur_ms> */
        int n = sscanf(line + 2, "%d %d %d %d", &a, &b, &c, &d);
        if (n >= 3) {
            if (n < 4) d = 140;
            int y1 = clamp_int(b - c / 2, 420, 3680);
            int y2 = clamp_int(y1 + c, 280, 3820);
            start_swipe_anim(tfd, clamp_int(a, 500, 3600), y1, clamp_int(a, 500, 3600), y2, d, 1);
        }
    } else if (line[0] == 'T' && line[1] == ' ') {
        cancel_swipe_anim(tfd);
        int n = sscanf(line + 2, "%d %d %d", &a, &b, &c);
        if (n >= 2) {
            if (n < 3) c = 85;
            do_human_tap(tfd, a, b, c);
        }
    } else if (line[0] == 'P' && line[1] == ' ') {
        cancel_swipe_anim(tfd);
        int n = sscanf(line + 2, "%d %d %d %d %d", &a, &b, &c, &d, &e);
        if (n >= 4) {
            if (n < 5) e = 320;
            do_human_pinch(tfd, a, b, c, d, e);
        }
    } else if (line[0] == 'K' && line[1] == 'D' && line[2] == ' ') {
        if (sscanf(line + 3, "%d", &a) == 1) {
            kbd_key_state(kbd_fd, a, 1);
        }
    } else if (line[0] == 'K' && line[1] == 'U' && line[2] == ' ') {
        if (sscanf(line + 3, "%d", &a) == 1) {
            kbd_key_state(kbd_fd, a, 0);
        }
    } else if (line[0] == 'K' && line[1] == 'R') {
        release_all_keys(kbd_fd);
    } else if (line[0] == 'K' && line[1] == ' ') {
        if (sscanf(line + 2, "%d", &a) == 1) {
            do_key_tap(kfd, a);
        }
    } else if (line[0] == 'R') {
        cancel_swipe_anim(tfd);
        release_all_slots(tfd);
        release_all_keys(kbd_fd);
    }
}

/* Locate virtio-serial port named "ah.touch" and ensure /dev/vportXpY exists */
static int find_touch_vport(char *out_path, size_t out_sz) {
    DIR *dir = opendir("/sys/class/virtio-ports");
    if (!dir) return -1;
    struct dirent *de;
    while ((de = readdir(dir)) != NULL) {
        if (strncmp(de->d_name, "vport", 5) != 0) continue;
        char name_path[256];
        snprintf(name_path, sizeof(name_path), "/sys/class/virtio-ports/%s/name", de->d_name);
        FILE *f = fopen(name_path, "r");
        if (!f) continue;
        char pname[64] = {0};
        if (fgets(pname, sizeof(pname), f)) {
            char *nl = strpbrk(pname, "\r\n");
            if (nl) *nl = '\0';
        }
        fclose(f);
        if (strcmp(pname, "ah.touch") == 0) {
            snprintf(out_path, out_sz, "/dev/%s", de->d_name);
            struct stat st;
            if (stat(out_path, &st) != 0) {
                char dev_file[256];
                snprintf(dev_file, sizeof(dev_file), "/sys/class/virtio-ports/%s/dev", de->d_name);
                FILE *df = fopen(dev_file, "r");
                if (df) {
                    unsigned int maj = 0, min = 0;
                    if (fscanf(df, "%u:%u", &maj, &min) == 2 && maj > 0) {
                        mknod(out_path, S_IFCHR | 0600, makedev(maj, min));
                    }
                    fclose(df);
                }
            }
            closedir(dir);
            return 0;
        }
    }
    closedir(dir);
    return -1;
}

int main(void) {
    signal(SIGTERM, on_signal);
    signal(SIGINT, on_signal);
    signal(SIGPIPE, SIG_IGN);

    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    g_rng_state = (uint32_t)(now.tv_nsec ^ (now.tv_sec * 2654435761u) ^ (uint32_t)getpid());
    if (g_rng_state == 0) g_rng_state = 0x13579BDFu;

    int tfd = -1;
    for (int tries = 0; tries < 40 && !g_stop; tries++) {
        tfd = create_touch_uinput();
        if (tfd >= 0) break;
        sleep_us(250000);
    }
    if (tfd < 0) {
        fprintf(stderr, "ah-touchd: failed to create uinput touchscreen: %s\n", strerror(errno));
        return 1;
    }

    int kfd = create_keys_uinput();
    int kbd_fd = create_keyboard_uinput();

    char vport[128] = {0};
    while (!g_stop) {
        if (find_touch_vport(vport, sizeof(vport)) != 0) {
            sleep_us(500000);
            continue;
        }
        int pfd = open(vport, O_RDONLY);
        if (pfd < 0) {
            sleep_us(300000);
            continue;
        }

        char line[256];
        size_t llen = 0;
        char rbuf[512];

        while (!g_stop) {
            struct pollfd pf;
            pf.fd = pfd;
            pf.events = POLLIN;
            pf.revents = 0;
            int wait_ms = g_anim.active ? 6 : 2000;
            int pr = poll(&pf, 1, wait_ms);
            if (pr < 0) {
                if (errno == EINTR) continue;
                break;
            }
            if (pr == 0) {
                tick_swipe_anim(tfd);
                continue;
            }
            if (pf.revents & (POLLERR | POLLNVAL)) {
                break;
            }
            if (pf.revents & POLLHUP) {
                /* Host disconnected TCP client; release any active finger/keys & wait briefly */
                cancel_swipe_anim(tfd);
                release_all_slots(tfd);
                release_all_keys(kbd_fd);
                sleep_us(50000);
                continue;
            }
            ssize_t n = read(pfd, rbuf, sizeof(rbuf));
            if (n <= 0) {
                if (n < 0 && (errno == EAGAIN || errno == EINTR)) continue;
                cancel_swipe_anim(tfd);
                release_all_slots(tfd);
                release_all_keys(kbd_fd);
                sleep_us(50000);
                break;
            }
            for (ssize_t i = 0; i < n; i++) {
                char ch = rbuf[i];
                if (ch == '\r') continue;
                if (ch == '\n') {
                    line[llen] = '\0';
                    if (llen > 0) {
                        handle_line(tfd, kfd, kbd_fd, line);
                    }
                    llen = 0;
                } else if (llen + 1 < sizeof(line)) {
                    line[llen++] = ch;
                }
            }
            tick_swipe_anim(tfd);
        }
        release_all_slots(tfd);
        release_all_keys(kbd_fd);
        close(pfd);
        sleep_us(150000);
    }

    release_all_slots(tfd);
    release_all_keys(kbd_fd);
    ioctl(tfd, UI_DEV_DESTROY);
    close(tfd);
    if (kfd >= 0) {
        ioctl(kfd, UI_DEV_DESTROY);
        close(kfd);
    }
    if (kbd_fd >= 0) {
        ioctl(kbd_fd, UI_DEV_DESTROY);
        close(kbd_fd);
    }
    return 0;
}
