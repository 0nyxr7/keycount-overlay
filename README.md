# keycount-overlay

A small Wayland overlay in the bottom-right corner that shows totals of left mouse clicks, right mouse clicks, and key presses.

## Privacy

Only totals are kept in memory. Key names, logs, and disk storage are not used. Restarting resets the counts to zero.

## Behavior

- Sits on the overlay layer, so it stays above fullscreen windows.
- Click-through: mouse clicks pass to the windows underneath.
- Redraws only when a count changes.

## Requirements

- Rust and Cargo
- A Wayland compositor with the `wlr-layer-shell` protocol (Hyprland, Sway, and others)
- Read access to `/dev/input` devices

## Input permissions

The program reads input devices directly through evdev, so your user must be in the `input` group:

```bash
sudo usermod -aG input $USER
```

Log out and log back in for the change to take effect.

## Build and run

```bash
cargo build --release
./target/release/keycount-overlay
```
