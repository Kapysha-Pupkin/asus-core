// SPDX-License-Identifier: GPL-2.0-only
// Compile with the driver body appended, without kernel headers or device access.
#include <assert.h>
#include <stdint.h>
#include <string.h>
#include <errno.h>
#include <stdbool.h>
typedef uint32_t u32;
#define U32_MAX UINT32_MAX
#define ASUS_WMI_DSTS_PRESENCE_BIT 0x10000
#define DMI_SYS_VENDOR 1
#define DMI_BOARD_NAME 2
#define DMI_PRODUCT_NAME 3
#define __init
#define __exit
#define MODULE_IMPORT_NS(x)
#define MODULE_LICENSE(x)
#define MODULE_DESCRIPTION(x)
#define module_init(x)
#define module_exit(x)
#define LED_CORE_SUSPENDRESUME 1
enum led_brightness { LED_OFF, LED_ON };
struct led_classdev {
    const char *name;
    int max_brightness, flags;
    int (*brightness_set_blocking)(struct led_classdev *,enum led_brightness);
};
static int reject, queries, writes, registered;
static u32 state, last;
static bool dmi_match(int key, const char *match) { return key != reject && *match; }
static int asus_wmi_get_devstate_dsts(u32 dev, u32 *out) {
    assert(dev == 0x4001b); queries++; *out = state; return 0;
}
static int asus_wmi_set_devstate(u32 dev, u32 value, u32 *out) {
    assert(registered && dev == 0x4001b && value <= 1);
    writes++; last = value; *out = 1; return 0;
}
static int led_classdev_register(void *parent, struct led_classdev *led) {
    assert(!parent && !strcmp(led->name, "ayuz::mic_effect"));
    registered++; return 0;
}
static void led_classdev_unregister(struct led_classdev *led) { registered--; }
#include "driver.inc"
int main(void) {
    for (reject=3; reject; reject--) assert(effect_init() == -ENODEV);
    assert(!queries);
    assert(effect_init() == -ENODEV);
    state = UINT32_MAX;
    assert(effect_init() == -ENODEV);
    assert(!registered && !writes);
    state = 0x10000;
    assert(effect_init() == 0 && registered == 1 && !writes);
    assert(effect_set(&effect_led, 2) == -EINVAL && !writes);
    assert(effect_set(&effect_led, LED_ON) == 0 && last == 1);
    assert(effect_set(&effect_led, LED_OFF) == 0 && !last && writes == 2);
    effect_exit();
    assert(!registered);
}
