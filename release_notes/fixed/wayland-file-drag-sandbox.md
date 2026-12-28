gpui_platform_linux: Let sandboxed apps, such as Flatpaks, open the files that are dragged
to them on Wayland. They only got paths that don't exist in their sandbox. The desktop's
file transfer portal now gives them read-only access to the dragged files.
