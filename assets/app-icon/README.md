# Celdas app icon

**Figure:** Blaise Pascal. He built the first mechanical calculator, a fitting figure for a spreadsheet.

**Style:** the tile is the figure's face, in flat geometric shapes, and one feature is a piece of what
the app does: one eye is the active cell. Pure vector: no raster, no gradients. Nodalia icon family: one historical
figure per app, one treatment per suite. This is the official icon; Preferences offers two more
drawings of the same idea, which come from the `nodalia-app-icon` crate.

**Tile:** 512 × 512 viewBox, rounded square `rx=112`, clipped; no border or roundel.

**Provenance:** an original drawing by Nodalia, written in code in
[nodalia-design](https://github.com/getnodalia/nodalia-design)'s `packages/app-icon`. No portrait or
other picture is traced or copied.

**Linux:** the hicolor icons (`hicolor/scalable` and every PNG size) put the tile on the Nodalix
app grid, like the Colloid icons around it: a 224 px tile inside a 256 px canvas (16 px margin),
a 51.5 px corner radius and a soft shadow. Every file is made by
`tools/app-icon` in [nodalia-design](https://github.com/getnodalia/nodalia-design). macOS, Windows and the 1024 px render keep the
full-bleed tile.

## Files

| File | Use |
|---|---|
| `celdas.svg` | master: the vector drawing on the full-bleed tile (canonical) |
| `celdas-1024.png` | 1024 px render of the full tile |
| `celdas-macos-512.png` | Runtime Dock icon on macOS (for `apps/celdas` to embed) |
| `celdas.icns` | macOS bundle icon (`CFBundleIconFile`) |
| `celdas.ico` | Windows exe icon, 16–256 px (embedded by `apps/celdas/build.rs`) |
| `hicolor/<size>/apps/dev.danielmiguelt.Celdas.png` | Linux icon theme, 16–512 px; the 256 px one is also the runtime window icon on Windows and Linux |
| `hicolor/scalable/apps/dev.danielmiguelt.Celdas.svg` | Linux scalable icon |
| `LICENSE.txt` | MIT OR Apache-2.0 |

The app ID is `dev.danielmiguelt.Celdas`. It's used for the hicolor icon names, the Wayland app
ID and `packaging/linux/dev.danielmiguelt.Celdas.desktop`.

## Regenerate

From a checkout of [nodalia-design](https://github.com/getnodalia/nodalia-design):

```bash
python3 tools/app-icon/apply.py celdas PATH/TO/celdas --old PATH/TO/celdas/assets/app-icon/celdas-1024.png
```

It writes every file here again, each in its own format, size and grid.
