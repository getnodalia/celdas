# Asset attribution

Every non-code asset in this repository (images, icons, fonts, example files, presets) is listed here with its author, source and licence. `cargo xtask assets` (part of `cargo xtask ci`) fails if an asset file is missing from this table.


Generated-in-code art is original and has no file to list: the UI icon set (`crates/ui-egui/src/icons.rs`), themes (`crates/engine/src/cmd/view.rs`), cell styles (`crates/engine/src/cmd/format.rs`), table styles (`crates/engine/src/tables.rs`), chart palettes and the sample workbooks (`crates/engine/src/sample.rs`).

| Asset | Author | Source | Licence | Notes |
|---|---|---|---|---|
| `nodalia_assistant` dependency: `assets/marks/{claude,gemini,mistral,openrouter,ollama}.svg` and their `.a8` renders | Simple Icons contributors | [simple-icons](https://github.com/simple-icons/simple-icons) (`claude`, `googlegemini`, `mistralai`, `openrouter`, `ollama`) via nodalia-design `packages/assistant/crate/assets/marks/` | CC0-1.0 | The AI providers' single-colour marks, unaltered, drawn by the assistant in one theme colour. The file licence does not cover the marks, which are trademarks of their owners and are used only to name the service the user connects. Dependency assets, no file copied into this repository. |
| `nodalia_assistant` dependency: `assets/marks/openai.svg` and its `.a8` render | LobeHub | [lobe-icons](https://github.com/lobehub/lobe-icons) `packages/static-svg/icons/openai.svg` via nodalia-design `packages/assistant/crate/assets/marks/` | MIT (© 2023 LobeHub) | OpenAI's mark, as above: a trademark of its owner, used only to name the service the user connects. Dependency asset, no file copied into this repository. |
| `nodalia_typography::INTER` (dependency font input) | The Inter Project Authors | [Inter](https://github.com/rsms/inter) via nodalia-design `packages/fonts/inter/` (`Inter[opsz,wght].ttf`, unmodified) | SIL Open Font License 1.1 (full upstream text in `NOTICE`) | The interface typeface of Nodalia Design, first in the UI and UI-bold chains (regular and semibold instances of the variable font). Dependency asset, no font file copied into this repository. |
| `epaint_default_fonts::EGUI_ICONS`, `epaint_default_fonts::EMOJI_ICON` (dependency font inputs) | John Slegers | [egui 6d518fc](https://github.com/getnodalia/foundation/tree/vendor/egui/main/tree/6d518fc799681571963842f95b55a6b68431b15a/crates/epaint_default_fonts/fonts), [emoji-icon-font](https://github.com/jslegers/emoji-icon-font) | MIT (Copyright (c) 2014 John Slegers; full upstream text in `NOTICE`) | egui-icons.ttf is the five-glyph subset; emoji-icon-font.ttf is the full monochrome fallback. Registered by the production default font definitions; dependency assets unmodified here, no font file copied into this repository. |
| `epaint_default_fonts::HACK_REGULAR` (dependency font input) | Source Foundry Authors (Hack; DejaVu and Bitstream Vera foundations) | [egui 6d518fc](https://github.com/getnodalia/foundation/tree/vendor/egui/main/tree/6d518fc799681571963842f95b55a6b68431b15a/crates/epaint_default_fonts/fonts), [Hack](https://github.com/source-foundry/Hack) | MIT + Bitstream Vera License (full upstream texts in `NOTICE`) | Hack-Regular.ttf is egui's bundled monospace face and Celdas's last-resort symbol fallback. Dependency asset unmodified here, no font file copied into this repository. |
| `epaint_default_fonts::NOTO_EMOJI_REGULAR` (dependency font input) | The Noto Project Authors | [egui 6d518fc](https://github.com/getnodalia/foundation/tree/vendor/egui/main/tree/6d518fc799681571963842f95b55a6b68431b15a/crates/epaint_default_fonts/fonts), [Noto Emoji](https://fonts.google.com/noto/specimen/Noto+Emoji) | SIL Open Font License 1.1 (full upstream text in `NOTICE`) | NotoEmoji-Regular.ttf is enabled by egui's `monochrome_emoji_fonts` feature and used as the monochrome emoji fallback. Dependency asset unmodified here, no font file copied into this repository. |
| `epaint_default_fonts::UBUNTU_LIGHT` (dependency font input) | Canonical Ltd. and the Ubuntu Font Family authors | [egui 6d518fc](https://github.com/getnodalia/foundation/tree/vendor/egui/main/tree/6d518fc799681571963842f95b55a6b68431b15a/crates/epaint_default_fonts/fonts), [Ubuntu font](https://design.ubuntu.com/font) | Ubuntu Font Licence 1.0 (full upstream text in `NOTICE`) | Ubuntu-Light.ttf is egui's default proportional face. Dependency asset unmodified here, no font file copied into this repository. |
| Regional format data in `crates/core/src/region.rs` (data, no file of its own) | Unicode, Inc. (Unicode CLDR) | [cldr-json](https://github.com/unicode-org/cldr-json) (`cldr-numbers-full`, `cldr-dates-full`) and ICU's CLDR 48 data | Unicode License v3 (`Unicode-3.0`; full text in `NOTICE`) | Separators, month and weekday names, AM/PM words, currency symbols and date order of the built-in regions. No CLDR file is copied into this repository. |
| `assets/app-icon/celdas.svg` | Celdas contributors | App icon: Blaise Pascal: the face in flat shapes; one eye is the active cell. Drawn in code by Nodalia | MIT OR Apache-2.0 (`assets/app-icon/LICENSE.txt`) |
| `packaging/macos/dmg/background.png` | @danielmigueltejedor | original work for this repository (2026-11-13), designed for Celdas in the Nodalia Design Language; flat shapes and Sora text (OFL-1.1); no third-party artwork | MIT OR Apache-2.0, like the code ([`LICENSE-MIT`](LICENSE-MIT), [`LICENSE-APACHE`](LICENSE-APACHE)) | Celdas macOS DMG window background, 1320 × 800 px; `packaging/macos/dmg/generate.py` turns it into `background.tiff` |
| `packaging/macos/dmg/background.tiff` | @danielmigueltejedor | Rendered from `packaging/macos/dmg/background.png` by `packaging/macos/dmg/generate.py` | MIT OR Apache-2.0, like the code ([`LICENSE-MIT`](LICENSE-MIT), [`LICENSE-APACHE`](LICENSE-APACHE)) | 1x + 2x HiDPI TIFF for the macOS DMG window; includes LittleCMS's built-in sRGB profile ("No copyright, use freely") |
| `assets/app-icon/celdas-1024.png` | Celdas contributors | App icon: Blaise Pascal: the face in flat shapes; one eye is the active cell. Drawn in code by Nodalia | MIT OR Apache-2.0 (`assets/app-icon/LICENSE.txt`) |
| `assets/app-icon/celdas-macos-512.png` | Celdas contributors | App icon: Blaise Pascal: the face in flat shapes; one eye is the active cell. Drawn in code by Nodalia | MIT OR Apache-2.0 (`assets/app-icon/LICENSE.txt`) |
| `assets/app-icon/celdas.icns` | Celdas contributors | App icon: Blaise Pascal: the face in flat shapes; one eye is the active cell. Drawn in code by Nodalia | MIT OR Apache-2.0 (`assets/app-icon/LICENSE.txt`) |
| `assets/app-icon/celdas.ico` | Celdas contributors | App icon: Blaise Pascal: the face in flat shapes; one eye is the active cell. Drawn in code by Nodalia | MIT OR Apache-2.0 (`assets/app-icon/LICENSE.txt`) |
| `assets/app-icon/hicolor/16x16/apps/dev.danielmiguelt.Celdas.png` | Celdas contributors | App icon: Blaise Pascal: the face in flat shapes; one eye is the active cell. Drawn in code by Nodalia | MIT OR Apache-2.0 (`assets/app-icon/LICENSE.txt`) |
| `assets/app-icon/hicolor/24x24/apps/dev.danielmiguelt.Celdas.png` | Celdas contributors | App icon: Blaise Pascal: the face in flat shapes; one eye is the active cell. Drawn in code by Nodalia | MIT OR Apache-2.0 (`assets/app-icon/LICENSE.txt`) |
| `assets/app-icon/hicolor/32x32/apps/dev.danielmiguelt.Celdas.png` | Celdas contributors | App icon: Blaise Pascal: the face in flat shapes; one eye is the active cell. Drawn in code by Nodalia | MIT OR Apache-2.0 (`assets/app-icon/LICENSE.txt`) |
| `assets/app-icon/hicolor/48x48/apps/dev.danielmiguelt.Celdas.png` | Celdas contributors | App icon: Blaise Pascal: the face in flat shapes; one eye is the active cell. Drawn in code by Nodalia | MIT OR Apache-2.0 (`assets/app-icon/LICENSE.txt`) |
| `assets/app-icon/hicolor/64x64/apps/dev.danielmiguelt.Celdas.png` | Celdas contributors | App icon: Blaise Pascal: the face in flat shapes; one eye is the active cell. Drawn in code by Nodalia | MIT OR Apache-2.0 (`assets/app-icon/LICENSE.txt`) |
| `assets/app-icon/hicolor/128x128/apps/dev.danielmiguelt.Celdas.png` | Celdas contributors | App icon: Blaise Pascal: the face in flat shapes; one eye is the active cell. Drawn in code by Nodalia | MIT OR Apache-2.0 (`assets/app-icon/LICENSE.txt`) |
| `assets/app-icon/hicolor/256x256/apps/dev.danielmiguelt.Celdas.png` | Celdas contributors | App icon: Blaise Pascal: the face in flat shapes; one eye is the active cell. Drawn in code by Nodalia | MIT OR Apache-2.0 (`assets/app-icon/LICENSE.txt`) |
| `assets/app-icon/hicolor/512x512/apps/dev.danielmiguelt.Celdas.png` | Celdas contributors | App icon: Blaise Pascal: the face in flat shapes; one eye is the active cell. Drawn in code by Nodalia | MIT OR Apache-2.0 (`assets/app-icon/LICENSE.txt`) |
| `assets/app-icon/hicolor/scalable/apps/dev.danielmiguelt.Celdas.svg` | Celdas contributors | App icon: Blaise Pascal: the face in flat shapes; one eye is the active cell. Drawn in code by Nodalia | MIT OR Apache-2.0 (`assets/app-icon/LICENSE.txt`) |
| `assets/app-icon/README.md` | GridCraft contributors | original | MIT OR Apache-2.0 | Icon documentation |
| `assets/app-icon/LICENSE.txt` | (licence text) | original | — | Licence of the app icon files |
| `docs/images/hero-sales.png` | GridCraft contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) showing an original sample workbook | MIT OR Apache-2.0 | README screenshot; no third-party content |
| `docs/images/budget.png` | GridCraft contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) showing an original sample workbook | MIT OR Apache-2.0 | README screenshot; no third-party content |
| `docs/images/grades-formulas.png` | GridCraft contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) showing an original sample workbook | MIT OR Apache-2.0 | README screenshot; no third-party content |
| `docs/images/dark-insert.png` | GridCraft contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) showing an original sample workbook | MIT OR Apache-2.0 | README screenshot; no third-party content |
| `docs/images/pivot.png` | GridCraft contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) showing an original sample workbook | MIT OR Apache-2.0 | README screenshot; no third-party content |
| `docs/images/format-chart.png` | GridCraft contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) showing an original sample workbook | MIT OR Apache-2.0 | README screenshot; no third-party content |
| `docs/images/page-break.png` | GridCraft contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) showing an original sample workbook | MIT OR Apache-2.0 | README screenshot; no third-party content |
| `docs/images/celdas-sales.png` | Celdas contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) showing the Quarterly Sales sample | MIT OR Apache-2.0 | README screenshot; no third-party content |
| `docs/images/celdas-dark.png` | Celdas contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) showing the Quarterly Sales sample in dark mode | MIT OR Apache-2.0 | README screenshot; no third-party content |
| `docs/images/celdas-formulas.png` | Celdas contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) showing the Gradebook sample | MIT OR Apache-2.0 | README screenshot; no third-party content |
| `docs/images/celdas-macros-editor.png` | Celdas contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) showing the Visual Basic editor on an original sample module | MIT OR Apache-2.0 | README screenshot; no third-party content |
| `docs/images/celdas-macros-debug-dark.png` | Celdas contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) showing a macro paused in the debugger in dark mode on an original sample module | MIT OR Apache-2.0 | README screenshot; no third-party content |
| `docs/images/celdas-macros-record-dialog.png` | Celdas contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) showing the Record Macro dialog set to record as Visual Basic | MIT OR Apache-2.0 | README screenshot; no third-party content |
| `docs/images/celdas-macros-record-vba.png` | Celdas contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) showing the Visual Basic editor with a recorded macro and the workbook and sheet modules | MIT OR Apache-2.0 | README screenshot; no third-party content |
| `docs/images/celdas-budget-dark.png` | Celdas contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) showing the Household Budget sample in dark mode | MIT OR Apache-2.0 | README screenshot; no third-party content |
| `docs/images/celdas-regional-format.png` | Celdas contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) with Spain's regional format, light theme | MIT OR Apache-2.0 | documentation screenshot; no third-party content |
| `docs/images/celdas-regional-format-dark.png` | Celdas contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) with Spain's regional format, dark theme | MIT OR Apache-2.0 | documentation screenshot; no third-party content |
| `docs/images/celdas-preferences.png` | Celdas contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) showing File › Options | MIT OR Apache-2.0 | README screenshot; no third-party content |
| `docs/images/celdas-shortcuts-dark.png` | Celdas contributors | screenshot of Celdas rendered offscreen (`crates/ui-egui/examples/snapshot.rs`) showing the Keyboard Shortcuts dialog | MIT OR Apache-2.0 | README screenshot; no third-party content |
| Core 14 AFM metric numbers in `crates/pdf/src/symbol.rs` (Symbol: character codes and advance widths) and `crates/pdf/src/metrics.rs` (Helvetica, Times and Courier advance widths); no font file | Adobe Systems Incorporated | Adobe's Core 14 AFM font metrics files (`Symbol.afm` 001.008 and the Helvetica, Times and Courier AFMs) | Adobe's Core 14 metrics notice: the files may be used, copied and distributed for any purpose and without charge, provided the notice is kept (quoted in `crates/pdf/src/metrics.rs`) | Numbers only, typed in from the public metrics. PDF export embeds none of these fonts: Symbol and the Times faces are base-14 fonts every PDF reader supplies, and non-Arabic text outside WinAnsiEncoding is set in a predefined, non-embedded Adobe-GB1 CID font |
| Unicode values of the Symbol encoding in `crates/pdf/src/symbol.rs` (the code-to-character map; numbers only, no file copied) | Unicode, Inc. | `symbol.txt`, "Adobe Symbol Encoding to Unicode", table version 1.0 (2011-07-12), at unicode.org/Public/MAPPINGS/VENDORS/ADOBE/ | Unicode, Inc.'s notice in the file: "Unicode, Inc. hereby grants the right to freely use the information supplied in this file in the creation of products supporting the Unicode Standard, and to make copies of this file in any form for internal or external distribution as long as this notice remains attached." The file is provided as-is, without warranties | Separate from Adobe's Core 14 notice (previous row), which covers the character codes and widths; the Unicode values come from this table |

Arabic PDF text uses Noto Sans Arabic from the optional [craft-fonts build input](https://github.com/getnodalia/foundation/tree/vendor/craft-fonts/main), pinned by the release workflow. Author: The Noto Project Authors. Licence: SIL Open Font License 1.1. Native unbundled export uses an installed Noto Sans Arabic face. No new asset file is committed.

## Nodalia Arco 1.250

Interface typefaces by The Nodalia Project Authors. [Foundation](https://github.com/getnodalia/foundation/tree/230b07dc968cd1d6dcfa50edc93f8310b3ea815a/fonts) supplies the static UI and monospace fonts under SIL OFL 1.1. Include the following licence with redistributed application assets.

Copyright 2026 The Nodalia Project Authors (https://github.com/getnodalia/foundation)

This Font Software is licensed under the SIL Open Font License, Version 1.1.
This license is copied below, and is also available with a FAQ at:
http://scripts.sil.org/OFL

-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply
to any document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION AND CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, embed, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,
in Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created
using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.


## Nodalia Emoji 1.0

Nodalia Emoji 1.0 by The Nodalia Project Authors uses the same SIL OFL 1.1 licence as Arco. The [Nodalia Design adapter](https://github.com/getnodalia/nodalia-design/tree/48b31a2c56e357e1d02616ac48fe7f03220eba20/packages/gtk/crate/fonts/nodalia-emoji) bundles the Foundation colour font. Keep the OFL and Unicode data notices with the distributed fonts.

UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 2001-2024 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.

SPDX-License-Identifier: Unicode-3.0
