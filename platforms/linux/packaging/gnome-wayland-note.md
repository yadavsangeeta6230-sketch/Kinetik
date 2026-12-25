# GNOME Wayland Note

GNOME's Mutter compositor intentionally does not implement the `wlr-layer-shell` protocol, so standalone Wayland wallpaper daemons cannot render behind desktop icons without a compositor extension.

## Recommended options
1. **Log in using "GNOME on Xorg"** from the login screen gear icon — M7Wallpaper uses EWMH `_NET_WM_WINDOW_TYPE_DESKTOP` + XRandR natively.
2. **Use a `wlr-layer-shell` compositor** such as KDE Plasma 6, Hyprland, Sway, River, Niri, Wayfire, Labwc, or COSMIC.
3. **Optional community bridge**: GNOME Shell extension work is planned for a future release to bridge the background actor safely.
