# Formula language

View → Interface language is the existing, persisted language preference. Choose **Español**
for Spanish formula entry and display. On first run the preference follows the system language.
English and the other interface languages currently use the English formula table and separators.

| Spanish | Canonical English |
| --- | --- |
| `SUMA` | `SUM` |
| `PROMEDIO` | `AVERAGE` |
| `SI` | `IF` |
| `CONTAR` | `COUNT` |
| `SUMAR.SI` | `SUMIF` |
| `CONTAR.SI` | `COUNTIF` |
| `BUSCARV` | `VLOOKUP` |
| `HOY` | `TODAY` |
| `VERDADERO`, `FALSO` | `TRUE`, `FALSE` (literals or function calls) |

Names are case-insensitive. The separators follow the region, not the language (see below): where
the decimal mark is a comma, formulas use decimal commas (`1,5`), semicolon arguments and
reference unions, and backslashes between array columns (`{1\2;3\4}`). For example,
`=SI(VERDADERO;SUMA(1,5;2,25);0)` evaluates to 3.75 in Spanish with Spain's region. A region with
a decimal point keeps comma arguments and comma array columns. English mode does not silently
translate Spanish aliases.

The cell editor, formula bar, Show Formulas, autocomplete, the Formula ribbon, Insert Function, and argument hints
use the selected formula language. Common Spanish function help is translated; functions
without a Spanish entry retain their English names/help. General interface labels and errors
fall back to English where Spanish translations are not provided. An edit captures its language
when it starts so switching the preference cannot reinterpret unfinished input.

Workbook/sheet names, table names, LET bindings and LAMBDA parameters take precedence over
aliases. Text, sheet names and table column names are unchanged. When a localized spelling
would collide with a name, displayed formulas retain the canonical spelling to preserve meaning.

Stored formulas, XLSX import/export, engine commands, control/API calls, CLI evaluation and
clipboard exchange retain strict English syntax. This also applies to advanced dialogs such as
Name Manager and conditional-format rules. Localization happens at the cell/formula-bar editor
boundary, including filling the selected range with Ctrl+Enter; it does not change the workbook
format or teach the calculation engine ambiguous aliases.

## Regional format

Preferences › General › Regional format chooses how numbers, dates, times and money are typed and
shown. It follows the system until a region is chosen, is saved with the preferences, and is
independent of the interface language. In Spain, `1.234,5` is a number and `3/2/2026` is
3 February; in the United States, `1,234.5` is and `2/3/2026` is the same day.

- The region changes how cells, chart labels, the status bar, dialog fields and CSV files read and
  look, and what `TEXT`, `FIXED`, `DOLLAR`, `VALUE`, `DATEVALUE`, `NUMBERVALUE` and joining a number
  to text give. Changing it recalculates the open workbooks.
- Built-in short date and time formats are the region's; a custom format such as `yyyy-mm-dd` keeps
  its order. Its box in Format Cells shows the canonical code.
- `.xlsx` files hold canonical values, formulas and format codes, so a workbook means the same
  wherever it opens.
- The command line, MCP, the control channel and macros are canonical (`1.5`, `m/d/yyyy`) on every
  machine. A command can say its text is spelled in a region with `typedIn` (`"es-ES"`), which is
  what the interface does.
- `app.region.set` with `{"region": "es-ES"}` or `{"region": "system"}` changes it.
  `NODALIA_REGION=es-ES` stands in for the system's region when starting the app.

![A sheet and Preferences with the format of Spain](images/celdas-regional-format.png)
