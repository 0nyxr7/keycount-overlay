# power-profiles

A terminal tool for managing CPU, GPU, Wi-Fi power, and Hyprland focus priority profiles on Intel laptops.

## Compatibility

- Intel CPU with `intel_pstate` and RAPL. AMD CPUs are not supported. CPU-related steps are skipped if the files are missing.
- Written for the Intel HD 630 integrated GPU. GPU frequency values may need changes for other Intel GPUs.
- Hyprland is needed only for the focus feature.
- Tested on Arch Linux.

## Dependencies

`iw`, `socat`, `jq`, `hyprctl` (with Hyprland), and `systemd`.

## Install

```bash
sudo install -m 755 bin/power /usr/local/bin/power
sudo install -m 644 udev/90-power-ac.rules /etc/udev/rules.d/
sudo udevadm control --reload

install -Dm644 systemd/power-focus.service ~/.config/systemd/user/power-focus.service
systemctl --user daemon-reload
systemctl --user enable --now power-focus.service
```

## Usage

```bash
power                 # menu
power healthy         # battery: 15W, powersave, turbo off, low-power
power gaming          # plugged in: 40W, performance, turbo on
power unlock          # remove the long-term power limit (hardware max)
power auto            # choose profile by AC state (udev calls this)
power wifi-ps y       # Wi-Fi power saving on (n = off)
power status          # show current values
power focus-once      # apply the focus tweak now
```

Every change prints the actual command and reads the value back from sysfs to verify it.

## Limits

- Settings apply at runtime and reset to defaults after reboot. Wi-Fi power saving persists through a NetworkManager config file.
- The focus tweak only changes CPU weight, not a hard limit. App units must be named `app-*`, which is the case for apps launched through uwsm or systemd.
- The script cannot reduce an app's RAM usage directly. Tools like zram are needed for that.

## Disclaimer

This tool changes system power limits and governors as root. The values (15W and 40W) were chosen for my own machine. Adjust them for yours and use it at your own risk.
