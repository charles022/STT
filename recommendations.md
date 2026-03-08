That looks **good**. You have Voxtype installed correctly, the default config and model were created, and `setup check` confirms the core pieces are in place. The two things you still need are:

1. a **typing backend** on Wayland, and
2. your preferred **trigger method**. ([GitHub][1])

## What your output means

### Already working

* The RPM installed successfully.
* Voxtype created:

  * `~/.config/voxtype/config.toml`
  * `~/.local/share/voxtype/models`
* It downloaded `base.en`.
* CPU backend auto-detected as **AVX2**.
* `setup check` shows the model and config are valid. ([GitHub][1])

### Not yet ideal

Your check says:

* `wtype` not installed
* `eitype` not installed
* `ydotool` not installed
* result: **clipboard-only fallback**, so Voxtype can transcribe, but it cannot directly type into the focused Wayland app yet. The project README recommends `wtype` on Wayland and specifically shows Fedora install commands using `dnf`, not `pacman`. ([GitHub][1])

## Next command to run

On Fedora, install the recommended Wayland typing backend:

```bash
sudo dnf install wtype wl-clipboard
```

`wl-clipboard` appears to already be present on your system, but including it is fine. This is the Fedora-recommended dependency set in the Voxtype docs. ([GitHub][1])

Then re-check:

```bash
voxtype setup check
```

You should then see `wtype` detected, and Voxtype should be able to type directly instead of requiring manual paste. ([GitHub][1])

## About the `input` group warning

Because you are on **Wayland**, you probably do **not** need to add yourself to the `input` group **if you use compositor keybindings**, which the project recommends. The `input` group is only needed for the built-in evdev hotkey / X11-style fallback. ([GitHub][1])

So you have two clean options:

### Recommended: compositor keybinding

Use your compositor to call:

```bash
voxtype record start
voxtype record stop
```

and disable the built-in hotkey in `~/.config/voxtype/config.toml`:

```toml
[hotkey]
enabled = false
```

That is the project’s recommended Wayland setup. ([GitHub][1])

### Alternative: built-in hotkey

If you specifically want Voxtype’s built-in hotkey handling, then add yourself to `input` and log out/back in:

```bash
sudo usermod -aG input $USER
```

But I would not do that first on Wayland unless you have a reason. ([GitHub][1])

## Best next-step sequence

I would do this:

```bash
sudo dnf install wtype wl-clipboard
voxtype setup check
```

Then edit your config:

```toml
[hotkey]
enabled = false
```

Then either run it directly:

```bash
voxtype daemon
```

or install the user service with the built-in setup command:

```bash
voxtype setup systemd
```

Voxtype documents `setup systemd` as the supported way to install/manage the user service. ([GitHub][1])

## About GPU acceleration on your machine

Voxtype supports optional Vulkan GPU acceleration on Intel, AMD, and NVIDIA, and the docs say Fedora should use:

```bash
sudo dnf install vulkan-loader
sudo voxtype setup gpu --enable
```

That said, on your hardware, I would get the **CPU path fully working first** before turning on GPU mode. You already have AVX2 auto-detected, which is a solid baseline. GPU is optional, not required for correctness. ([GitHub][1])

## One small correction to the on-screen guidance

Your `setup check` output suggested:

```bash
sudo pacman -S wtype
```

That is clearly Arch-specific. For Fedora, the project README says:

```bash
sudo dnf install wtype
```

So the tool’s generic hint is a bit sloppy there; your Fedora command should be `dnf`. ([GitHub][1])

## Bottom line

You are basically past installation now. The main missing piece is:

```bash
sudo dnf install wtype wl-clipboard
```

After that, use compositor keybindings and disable Voxtype’s built-in hotkey unless you explicitly want the evdev/input-group route. ([GitHub][1])

If you want, I’ll give you the exact `config.toml` edit plus a Fedora/Wayland-ready systemd user-service workflow and keybinding setup.

[1]: https://github.com/peteonrails/voxtype "GitHub - peteonrails/voxtype: Voice-to-text with push-to-talk for Wayland compositors · GitHub"

