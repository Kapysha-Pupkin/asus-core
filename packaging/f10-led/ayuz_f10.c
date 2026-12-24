// SPDX-License-Identifier: GPL-2.0-only
/* Optional microphone effects LED on ASUS Zenbook UX3405CA. */
#include <linux/dmi.h>
#include <linux/leds.h>
#include <linux/module.h>
#include <linux/platform_data/x86/asus-wmi.h>

#define ASUS_MIC_EFFECT_LED 0x0004001b

static int effect_set(struct led_classdev *led, enum led_brightness value)
{
	u32 result;
	int err;

	if (value != LED_OFF && value != 1)
		return -EINVAL;
	err = asus_wmi_set_devstate(ASUS_MIC_EFFECT_LED, value, &result);
	if (err)
		return err;
	return result == 1 ? 0 : -EIO;
}

static struct led_classdev effect_led = {
	.name = "ayuz::mic_effect",
	.max_brightness = 1,
	.brightness_set_blocking = effect_set,
	.flags = LED_CORE_SUSPENDRESUME,
};

static int __init effect_init(void)
{
	u32 status;
	int err;

	if (!dmi_match(DMI_SYS_VENDOR, "ASUSTeK COMPUTER INC.") ||
	    !dmi_match(DMI_BOARD_NAME, "UX3405CA") ||
	    !dmi_match(DMI_PRODUCT_NAME, "ASUS Zenbook 14 UX3405CA_UX3405CA"))
		return -ENODEV;

	/* ASUS checks bit 16 of DSTS before using DEVS. No probing by writing. */
	err = asus_wmi_get_devstate_dsts(ASUS_MIC_EFFECT_LED, &status);
	if (err)
		return err;
	if (status == U32_MAX || !(status & ASUS_WMI_DSTS_PRESENCE_BIT))
		return -ENODEV;
	return led_classdev_register(NULL, &effect_led);
}

static void __exit effect_exit(void)
{
	led_classdev_unregister(&effect_led);
}

module_init(effect_init);
module_exit(effect_exit);
MODULE_IMPORT_NS("ASUS_WMI");
MODULE_DESCRIPTION("ASUS UX3405CA microphone effects indicator");
MODULE_LICENSE("GPL");
