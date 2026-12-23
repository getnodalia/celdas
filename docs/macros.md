# Macros

> **Last updated:** 2026-12-23 · **Change:** minor (`OnTime`, `OnKey`, `CommandBars` and values given to cells without `.Value`; earlier: PivotTables from VBA, `Application.Match` and names with a dot; earlier: VBA files, `WithEvents` on Excel objects, date and icon filters, sheets between workbooks; earlier: the whole VBA language: classes with events and interfaces, `Type`, `GoSub`, `Resume`, arguments by reference; earlier: VBA macros that ask, variables that stay, change events on undo and on inserting or deleting; earlier: VBA colours, conditional formats, validation, sorting, charts and more events; earlier: VBA tables, filters with criteria, SpecialCells, sheets, RegExp and files; earlier: VBA events, defined names, multi-area ranges and R1C1 formulas; earlier: form buttons run macros, `macro.run` takes `output`, and a button action kept in a hidden name comes back on reopen only while the file still agrees with it; earlier: a close that waits on the step editor's question runs in the editor's window, and a further close asked meanwhile waits for the answer or is refused; earlier: closing a workbook or quitting asks about the step editor's unsaved draft first; recording macros and the management commands; Record Macro takes a name, shortcut and description; the macro interface: Automate › Macros, the Macros and Record Macro dialogs, the step editor, shortcuts)

Celdas macros are typed, declarative lists of commands, not VBA. Every step runs a Celdas
command (the same ids the ribbon, CLI and MCP use) or one of three bounded control steps. A macro
declares the inputs it works on, runs as one undo step, rolls all workbook changes back on an
error (a file it already wrote stays), checks where its results will land before it writes them,
and does not touch files without permission.
Agents run macros with `macro.run` like any other command.

This page describes the engine, its commands and the macro interface in the window.


## A macro

```json
{
  "name": "Totals",
  "description": "Adds a total next to the amounts",
  "inputs": [{"name": "Input", "header": true, "cols": [2, 2], "colTypes": ["text", "number"]}],
  "output": {"anchor": "Input.right(2).cell(1,2)", "onConflict": "ask"},
  "steps": [
    {"type": "command", "id": "cell.set", "params": {"cell": "Output", "input": "Total"}},
    {"type": "command", "id": "cell.set", "params": {"cell": "Output.offset(1,0)", "input": "=SUM({{Input.data.col(2)}})"}},
    {"type": "repeat", "over": "Input.data", "of": "rows", "max": 1000, "body": [
      {"type": "if", "cell": "Row.cell(1,2)", "op": "gt", "value": 100,
       "then": [{"type": "command", "id": "home.bold", "params": {"range": "Row"}}]}
    ]},
    {"type": "stop", "message": "Done."}
  ],
  "permissions": []
}
```

- **Steps**: `command` (`id`, `params`), `repeat` (each row or column of `over`, at most `max`
  times), `if` (`cell` compared with `value` by `eq`, `ne`, `gt`, `ge`, `lt`, `le`, `empty`,
  `notEmpty` or `contains`; `then` and `else` lists) and `stop` (`message`; `rollback: true`
  undoes the run). Every step can carry `enabled`, `breakpoint` and `note`. The short form
  `{"command": "cell.set", "params": {…}}` is accepted for a command step.
- **Inputs**: `kind` (`cell` or `range`), `rows` and `cols` as `[min, max]` (0 for no maximum;
  rows exclude the header), `header`, `colTypes` (`number`, `text`, `date`, `bool`, `any`),
  `nonEmpty` and `defaultRef`. These declare what a range must look like for the macro to work
  on it. An input's name is letters, digits and `_`, starting with a letter, and is neither a
  token of its own (`Output`, `Row`, `Column`, `Name`) nor something that reads as a cell
  reference (`Q1`), so a step written with plain A1 text keeps meaning the cell. The declaration
  is checked as a whole: neither `rows` nor `cols` may have a least above its most, a `cell` input
  has one row and one column (`[1, 1]`, or the default `[1, 0]`), no header and at most one column
  type, and no input lists more column types than it allows columns. A run binds each input
  to the range it is given, its default, or (for the first input) the selection, and refuses
  with messages that name the cells: "Input column 2 (Amount) must hold numbers; C4 holds text."
- **Limits**: 1,000 macros a workbook, 10,000 steps a macro, Repeat and If nested 4 deep, and 64
  inputs a macro. Names (of macros and inputs) and command ids are at most 255 characters;
  descriptions, step notes, Stop messages and If values (as JSON) 4,096; references and tokens
  (`output.anchor`, `defaultRef`, a Repeat's `over`, an If's `cell`) 1,024; a shortcut 64. A
  macro lists at most 256 permissions, each a command id, and an input at most 16,384 column
  types. One-line fields hold no line breaks or other control characters, and a command id is
  letters, digits, `.` and `_`. A command step's `params` are bounded only by the size of the
  whole macro (4,194,304 characters of JSON). A macro read from a file that breaks any of these is
  left out with a warning; it is never changed to fit. When a macro runs, a Repeat whose range has
  more rows or columns than its `max` is refused, and a run executes at most 100,000 steps (each
  pass through a Repeat counts), passes its commands at most 256 MB of parameters, all steps
  together, and takes at most 60 seconds, all three shared by the footprint dry runs and the run
  itself (`timeLimit` to change the time; the web build has no clock, so there only the step and
  parameter limits apply). The debugger gives each of its actions the time limit on its own.

## Tokens

References in step parameters can be tokens, worked out when the step runs:

| Token | Means |
|---|---|
| `Input`, or another input's name | the range the input is bound to |
| `Output` | the output rule's anchor |
| `Row`, `Column` | the current row or column of the Repeat around the step |
| `Name:Total` | a defined name, or a table's data |

Methods narrow or move a range and chain: `col(2)` or `col("Amount")`, `row(1)`, `cols(2..3)`,
`rows(2..)`, `cell(r,c)` (relative to the top-left cell; `cell(0,1)` is the cell above),
`offset(r,c)`, `resize(h,w)`, `data` (without the header row), `below(n)` and `right(n)`.
`col("Amount")` looks the name up in an input's header row, directly or after `data`; on a range
without a header row it is refused. A defined name can hold periods: `Name:Sales.Q1` is the name
`Sales.Q1`, and `Name:Sales.Q1.cell(1,1)` its first cell, because the longest name or table that
exists is used and methods follow it.

Write a token as the whole value of a reference parameter (`cell`, `range`, `target`, keys ending
in `Cell` or `Range`…), as `{"$ref": "Input.col(2)"}` anywhere, or as `{{Input.col(2)}}` inside
any string, such as a formula; `{{{{` in a string is a literal `{{`, and `{"$text": "Output"}`
anywhere is the text as it is, never read as a token or for `{{…}}` (a defined name called
`Output`, or `Dear {{name}}`). Under the general keys that
other commands use for plain words (`to`, `from`, `at`, `area`, `source`, `target`,
`destination`, `location`), a bare `Row` or `Column` stays text (a replacement word, a pivot
area); write `Row.col(2)`, `{{Row}}` or `{"$ref": "Row"}` there. Plain A1 references stay
absolute; a `Name:` anchor follows inserted rows. A reference with a sheet name is never a token,
so `Output!A1` is a cell on a sheet called Output, even when a token or input has that name.
`Input.data` on a range that is only a header row, and `Name:` of a table with no data rows, are
refused rather than read as the header.

## Running

`macro.run {name, inputs?, output?, onConflict?, overwrite?, approve?, timeLimit?}` (`output`
replaces the macro's output anchor for this run, as a form button that sends the output elsewhere
does; `macro.check` and the debugger take it too). The policy and the approval go by the macro as
it is stored; the footprint, the conflict rule and the check of each step work on the cells
`output` names, so data there is protected as at the macro's own anchor. An `output` that isn't
reference text of at most 1,024 characters, or that names no cell (a bad reference, a sheet that
doesn't exist, a cell outside the grid), is refused before anything runs:

1. **Policy.** File commands other than Properties, exports and printing (such as Open, Save
   and Close), app, window (including New Window, Hide and Unhide), automate and macro commands,
   Undo and Redo, and pressing a form control (`control.press`), never run in a macro. File ›
   Properties runs, and so do exports and printing (`file.exportPdf`, `exportCsv`, `exportHtml`, `print`, `printPreview`, `saveBytes`)
   that only produce bytes. Reading or writing a file (`data.getData`, `data.fromTextCsv`,
   `insert.picture` or `pageLayout.background` with a `path`, or an export or print with a
   `path`) needs the command in the macro's `permissions`. Any `path` other than `null` counts,
   including a blank one and a token, and the policy is checked again on the parameters as they
   are when the step runs. A macro that touches files, or that came with a workbook opened from
   a file, runs once the person approves it: the call fails with `approve: …` and runs with
   `approve: true`. Approval lasts for the session, until the macro changes. Every step other
   than an approved file step runs inside the file sandbox that scripts use, so no other
   parameter reaches a file either.
2. **Footprint.** Unless the conflict rule is `overwrite`, the macro first runs in dry-run mode on
   the real workbook, and everything is put back. Cells it would write outside its inputs that
   hold data, and sheets and objects it would delete, are conflicts, handled by `onConflict` (or
   the macro's `output.onConflict`): `ask` (the call fails with `confirm: …`; `overwrite: true`
   answers it), `fail`, `overwrite`, `shiftDown` or `shiftRight` (Insert Cells makes room, then
   the footprint is checked again). Steps that touch files, and Solver, end the dry run early;
   the footprint then says it is partial. Unless the rule is `overwrite`, the run also checks
   every step as it goes, since the footprint can miss a write: it is partial, or a value such as
   RAND or NOW sends the run another way than the dry run. A step that writes over cells, sheets
   or objects that held data when the run started stops the run and rolls the workbook back (a
   file already written stays): it asks (`confirm: …`) under `ask` and fails otherwise, since
   shifting can't make room that late. Moving cells that hold data, as inserting or deleting rows
   or cells above them does, counts as writing over them, in the footprint and in this check, and
   so does a formula whose references such a move rewrites: both compare cells by place, so they
   may ask about data that only moved, never the other way.
3. **Run.** One undo step, "Run Macro: Totals". Any error rolls the whole run back and names the
   step: `Step 3.1 (cell.set): …` (paths are 1-based; `2.1` is inside a Repeat, `4.then.1` inside
   an If). The message ends "Nothing was changed.", or names the files the run already wrote,
   which stay. An input the macro doesn't have, an input that isn't reference text, and
   `onConflict`, `overwrite`, `approve` or `timeLimit` of the wrong kind are refused rather than
   ignored. When a step inserts, deletes or moves sheets, rows, columns or cells, the inputs, the
   output and the range of a Repeat in progress move with their cells, as references in formulas
   do; a step that deletes one of them, or changes the size of a range a Repeat is going over,
   stops the run.

`macro.check {name, inputs?, output?, onConflict?, overwrite?, timeLimit?}` reports the bound
inputs, the output anchor (`output` when given), any approval needed and the footprint, and puts
back everything the dry run changed. `ok` says whether `macro.run` with the same parameters would go ahead without a question;
when it wouldn't, `errors` says why: the run would fail at a step, a Stop step rolls it back, it
would write over data under `ask` or `fail`, shifting can't make room (the check shifts and
checks again, then puts everything back), or the run would go past
the step or parameter limit counting the dry runs before it. The random numbers RAND gives move
on, as after any recalculation.

## Debugging

`macro.debug {action, …}` runs a macro a step at a time. The actions are:

- `start` with `name` and the options of `macro.run` (`inputs`, `onConflict`, `overwrite`,
  `approve`, `timeLimit`), refused as `macro.run` refuses them when they are of the wrong kind. The
  checks, the approval and the footprint come first, as for `macro.run`; then the run pauses
  before its first step.
- `step` runs the next step; `continue` runs to the next breakpoint or the end; `runTo` (`step`:
  a path) runs to that step, stopping at a breakpoint on the way.
- `stop` ends the run: `keep: true` keeps the changes as one undo step, otherwise they are rolled
  back.
- `state` answers without running anything (the default while a macro is being debugged).

`breakpoints` (a list of step paths of the macro, at most 10,000) can be given with any action and
replaces the list set before; `breakpointsOnly: true` makes the list replace the steps' own
breakpoint flags, also when it is given without a list. An unknown action, a breakpoint or `runTo`
path the macro doesn't have, and `keep` or `breakpointsOnly` that isn't `true` or `false` are
refused before anything changes. The time limit applies to each action on its own (`start` with
its dry runs, and each `step`, `continue` or `runTo`); the step and parameter limits apply to the
whole run, counting the dry runs.

Each answer gives the next step with its parameters as they would run (a Repeat over whole rows or
columns shows the part of the sheet in use, as the run goes over it), the parameters of the step
that just ran, the steps the run has executed (the dry runs not counted), and what the run has
changed in its workbook: `changed` lists at most 500 entries (cell ranges, and sheets added,
deleted or renamed) and `changedCells` counts the changed cells on the sheets it had at the start. `shifted` names the rule that made
room at the start, and `wroteFiles` the files the run wrote, which stay when the run is rolled
back; the answer to a rolled-back run says so in `message`. A run that ends (its last step, a
Stop step, or a failed step, which rolls it back) or is stopped answers with `state` `finished`,
`stopped` or `failed`.

While a macro is being debugged, its workbook is locked between steps: only `macro.debug`, queries
(commands that only read), commands that look around (`selection.*`, Select All, `sheet.activate`,
`sheet.next` and `sheet.previous`, Go To, Go To Special, Find, Copy and the zoom commands), Switch
Window, Close (which ends the run with its workbook) and Automate › Stop Action run there.
Everything else, undoable or not, saving included, is refused with "Finish or stop the macro
first", also when another command runs it (stopping Record Actions saves a script), and so is
`macro.check`, whose dry run runs the macro's steps. Other
workbooks stay editable. The person may look around between steps: before the next step runs, the
debugger puts the active sheet and the selection back where the run left them, so the run goes on
as `macro.run` would run it. A zoom change made meanwhile is part of the run, and is undone with
it. Stop Action rolls the run back and ends it, and its answer names the macro. The debugger runs
on its own, never as a step of a script or macro, and is never recorded.

## Recording

`macro.record` toggles recording. Starting takes `relative` (default true; `false` for absolute
references) and, from the Record Macro dialog, `name`, `shortcut` and `description`: the macro's
name, its Ctrl+Shift shortcut letter (`"Ctrl+Shift+M"` or `"M"`) and its description. They are
checked at once, so a name that is taken (a kept one included), too long or holds line breaks, or a
letter that Celdas or another macro uses, is refused before anything is recorded. Without a name
the macro is called `Macro1`, `Macro2` and so on. A `name` or `description` given when stopping wins
over the one given when starting; a name that another macro has by then gets a suffix, such as `Tidy
(2)`, so stopping never replaces a macro, and a shortcut another macro took meanwhile is left off,
which the result says in `shortcutDropped`. `cancel: true` ends a recording without saving it, the
way out of one whose macro can't be saved. A parameter the call would ignore is refused: `relative`
or `shortcut` when stopping, `stop: false` while recording, anything beside `cancel: true`, and one
of the wrong kind. The macro is saved in the workbook where recording started, even if another one
is active; if that workbook was closed, stopping ends the recording without saving it. When saving
the recording fails (a name the check refuses, a workbook at its macro limit, a macro being debugged
in that workbook), recording goes on, so stopping again keeps what was recorded. The person recorded
the macro, so in a workbook opened from a file it runs without the approval a macro that came with
the file needs, until it changes.

A recording keeps up to 100,000 commands and 64 MB of them as JSON, and a macro holds up to
10,000 steps and 4,194,304 characters of JSON. The steps past any of these limits, and steps
recorded in another workbook, are left out and counted in `dropped`.

With relative references the selection when recording starts is the example input: references in
and near it on its sheet become tokens (on another sheet `C4` stays that sheet's `C4`), and the
input's shape, header and column types are inferred from it as it was when recording started,
before the recorded steps changed it. Recorded text that playback would read as a token stays
text: a reference parameter that reads as one (a defined name called `Output`) is written
`{"$text": "Output"}`, and `{{` in a string is written `{{{{`. Toggles such as Bold are recorded
with the state they set (`"on": true`), also inside a script run, so playing them back sets them
rather than flipping them.

Commands a macro may not run are left out and listed in `skipped`, also from the steps of a macro
or script run while recording. A macro run while recording is replaced by its steps when it has
no inputs, no output and only plain commands (otherwise it is left out and listed), and an
Automate script run by the steps it ran, without a step that only opened a dialog (a menu-style
call without its parameters). Both are kept as they ran, so editing or deleting the macro or
script before the recording stops changes nothing; a run whose steps did not fit in the
recording's 64 MB is left out and listed.

### Recording as Visual Basic

`macro.record {as: "vba"}` records the same commands, but saves them as a `Sub` in the workbook's
VBA project instead of as a Celdas macro (the Record Macro dialog offers it as "Record as: Visual
Basic"). The macro's name becomes the procedure's name, cleaned up to be one (spaces and
punctuation become `_`; a name that is taken gets a number), the description becomes comments above
it, and the `Sub` is added to the last standard module, or to a new `ModuleN`. A workbook without a
project gets one. What was recorded reads like what Excel's recorder writes: `Range("B2").Value =
"x"`, `Selection.Font.Bold = True`, `Range("A1:C3").Borders.LineStyle = xlContinuous`,
`Rows("4:4").Insert`, `Range("A1:B9").Sort Key1:=…`, `Sheets("Hoja1").Activate`. Each command is
translated one for one and the result is tested against the command (the same steps run as
commands and as VBA leave the workbook identical). A command with no VBA translation is not lost
silently: it becomes a `' Not recorded as code: <id>` comment and the result lists it in
`skipped`. Recording as VBA is always absolute (relative references and the shortcut are for Celdas
macros; the result says `shortcutDropped` when one was given), and the result is
`{recording: false, as: "vba", saved, module, steps, dropped, skipped}`.

Undo while recording works as in Excel: `edit.undo` is left out (a macro never runs it), and the
step it undid stays in the recording, so playing the recording back makes that edit again.

Celdas keeps the Ctrl+Shift letters it uses itself on some platform: F, G, H, J, K, L, R, S, T
and Z (`macros::RESERVED_SHORTCUTS`). A shortcut a file brings with it on one of these letters is
kept but does not run the macro.

## Other commands and storage

`macro.list`, `macro.get`, `macro.save {macro, replace?}`, `macro.delete` and `macro.rename
{name, to}`. Saving under a name a macro has is refused unless `replace: true` is passed, and
renaming to one is refused; names compare ignoring the case of the letters A to Z. A renamed macro is checked
against every limit again, its size included. Saving, renaming and deleting are undoable.
Renaming a macro also renames it in the form buttons that run it.

## Form buttons

A form button (Insert › Controls › Button, `insert.button`) runs a macro or one command when it is
pressed (`control.press {id, approve?, onConflict?}`). `control.assign {id, macro, input?,
output?}` makes it run a macro, on the selection when it is pressed (`input: "selection"`, the
default) or always on one range (`input: "B2:D9"`), with an optional output cell; `control.assign
{id, command, params}` makes it run a command with fixed parameters. A macro runs through
`macro.run` with its checks; a command goes through the same policy as a macro step and runs, as
a step does, inside the scripts' file sandbox unless it is an approved file command, so a button
in a workbook opened from a file asks before it runs anything. Like a step, a button's command
never opens a web page or a dialog: `link.open` is refused when it is assigned or comes in from
a file, and a command that would open a dialog or a page once it runs (a command given no
parameters opens its dialog) is refused then, with the request dropped and nothing done.
In the window, a press that asks (approve the action, or overwrite data in the macro's way) opens
a prompt whose answer applies only to what it asked about: if the workbook, the sheet, the
button, its action, its macro or the selection changes while the prompt is open (an agent
reassigns the button), the answer runs nothing and the next press asks again.

In xlsx a button carries its macro as Excel writes it (`macro="[0]!Name"`, a macro run on the
selection). A command, a fixed input range or an output cell has no place there and is kept in a
hidden defined name (`_gc_control_actions_<k>`), keyed by the sheet, the button's place, name and
anchor cell. When the file is opened the hidden name is removed and each kept action goes back
onto its button only when the file still agrees with it: a kept macro action needs the file to
assign that macro still, so an assignment removed in another application stays removed and a
button given another macro keeps that one; a kept command needs the file to assign no macro. A
button whose name, anchor cell or place changed, or which another application removed, gets no
kept action.

Macros are saved in the workbook: as a field in Celdas's JSON format, and in xlsx as hidden
defined names (`_gc_macro_<n>_<k>`, the macro's JSON split into string literals within Excel's
limits), which other spreadsheet applications keep but do not run. A visible name of that shape
is someone's own name: opening a file leaves it alone, and saving stores the macros under indices
it does not use.

Each macro carries its format version, `v` (1 in this version; a missing `v` reads as 1). When a
file is opened, a macro in a newer format (a `v` above 1) is kept unread, with a warning: this
version can't show or run it, and saving writes it back unchanged, so the newer
version gets it back whole. It is never read in part. Kept macros count toward the 1,000-macro
limit after the readable ones, and one too large for an xlsx file is left out. They count when a
macro is added too (saving, or stopping a recording, is refused once readable and kept macros
together reach 1,000, and the message says how many are kept), so a save holds no more macros
than the next open keeps. Their names are taken: saving or renaming a macro to one is refused, and
a recording gets a suffix. A macro that is
damaged or over the limits is left out with one warning, and the rest of the workbook and its
other macros open; a macro that was left out is not in the saved file.

## In the window

- **Automate › Macros group.** Macros opens the Macros dialog. Record Macro opens the Record
  Macro dialog (name, Ctrl+Shift shortcut letter, description, Use Relative References); OK
  starts recording and stays off while the name or the letter cannot be used, with the reason
  under the fields. While recording, the button reads Stop Recording, the status bar shows a red
  dot, "Recording · N steps" and Stop, and Use Relative References is locked. Run Macro runs the
  macro run last (or the only one); its menu lists the recent macros, then every macro. New
  Macro opens the step editor on a new macro.
- **Macros dialog** (Automate › Macros, View › Macros, Alt+F8). It lists the workbook's macros
  (with their shortcuts), then its Automate scripts, and says when the file carries a VBA project.
  Scripts that came with an opened file stay disabled until Trust Scripts (`automate.trustScripts`)
  trusts them for the session. Run runs the selected macro on the selection or the selected
  script; Step Into, Edit and Create open the step editor; Delete asks first; Options sets a
  macro's shortcut letter and description. The dialog keeps the result of `view.macros`, as before
  macros existed.
- **Step editor.** A resizable window that works on a draft and saves it with `macro.save`; in a
  narrow app window it is no larger than the window and its toolbar wraps onto a second row. The
  step list shows each step's number, a breakpoint dot in the gutter (click to set or clear), a
  category icon, a summary, an error marker and an enabled checkbox; Repeat bodies and If branches
  are indented under their step, and rows drag to reorder within their list. Add Step opens a
  command picker (control steps first; commands a macro may never run are left out); Duplicate and
  Delete act on the selected step. The inspector's Details tab edits the selected step, with
  reference boxes that take a typed reference or a selection on the grid and switch between a
  token relative to the example input (Rel) and an absolute reference (Abs); the Inputs tab sets
  each input's shape, header and column types, and Use current selection as example infers them;
  the Output tab sets the anchor and what to do when results would land on data. The editor
  belongs to the workbook it opened in: while another workbook is active it says so and Save,
  Check, Run and Debug wait until that workbook is active again, and closing the workbook closes
  the editor. A draft with unsaved changes counts as unsaved work when its workbook closes (File >
  Close, Cmd+W, a window's close button), or the window that shows the editor closes while the
  workbook stays open in another: the editor first asks Save changes to the macro, even if the
  workbook itself is saved; Save or Don't Save goes on with the close, in the window it was asked
  in (whichever window was activated meanwhile), and a workbook that closes then asks about its
  own unsaved changes, and Cancel keeps both open. While the question stands, a further request
  for the same close (Cmd+W again, the window's close button) waits for the answer without a
  second question, and the close then runs once; a request for a different close (the whole
  workbook while only the editor's window was closing, or the reverse) is refused with the reason
  until the question is answered. A new macro that has not been edited does not ask. It keeps its
  window until it closes itself: another dialog asked for meanwhile is refused with a message, and
  closing the app (its window's close button, Quit, Cmd+Q) first asks about the editor's debug
  run and unsaved steps, in the editor's window, then about each unsaved workbook in its window;
  Cancel at any of these questions stops the quit with every window open (a draft already
  discarded with Don't Save stays discarded).
- **Debug bar.** Check dry-runs the macro and colours the grid: inputs blue, the cells it writes
  green, the cells among them that hold data red. Run runs it as one undo step. Step, Continue and
  Run to Here start the debugger when needed (`macro.debug` with the editor's breakpoints and
  `breakpointsOnly: true`, so a dot cleared while paused takes effect at once); the current step is
  selected, its parameters are shown as they will run, and its target is outlined on the grid.
  Stop asks whether to keep the changes so far or undo them. While a macro is debugged the status
  bar says "Debugging" with the macro's name, and Show reopens the editor.
- **Questions.** A macro that needs approval offers Run; a macro whose output would land on data
  offers Overwrite, Shift Down and Shift Right. Each button runs the command again with
  `approve: true` or the chosen `onConflict`, in the workbook that asked: an answer given while
  another workbook is active does nothing and says why.
- **Shortcuts.** Ctrl+Shift+letter (⌘⇧letter on a Mac) on the grid runs the macro with that
  letter. The letters Celdas uses itself keep their own meaning.

Commands with empty parameters never open these dialogs: `macro.record {}` starts recording
under the next free name, and the dialogs are opened only from the ribbon, the menus and keys.

## Automate scripts and VBA

Automate scripts (`automate.recordActions`, `newScript`, `allScripts`, `runScript`,
`deleteScript`) are an older, separate feature. They keep their commands, parameters, storage
(`_sc_scripts`) and results, and View › Macros (`view.macros`) still lists them. Macro commands
neither read nor change their storage; a recording keeps the steps a script run ran while it
recorded. A workbook can hold a script and a macro with the same name.

A VBA project in an `.xlsm` or `.xltm` file is preserved on save and run through the `vba.*`
commands ([VBA macros](#vba-macros)). Celdas macros are stored apart from it. Saving an open workbook with VBA as `.xlsx` or `.xltx` is refused:
choose `.xlsm` or `.xltm` to keep the project. Programmatic `file.save`, `file.saveAs` and
`file.saveBytes` callers can explicitly pass `discardVba: true` to produce a macro-free Excel
file. Other export formats remain separate exports and do not preserve VBA.

## VBA macros

The procedures of a workbook's `vbaProject.bin` run in the engine, in the language of the `celdas-vba`
crate (a lexer, parser and interpreter for VBA: modules and classes, `Sub`/`Function`, `Dim` with
types, `With`, `For Each`, `Select Case`, `On Error`, arrays, `Collection`, `Scripting.Dictionary`,
the string, math, date and `Format` functions) and an Excel object model behind it.

- `vba.list {}` → the project's modules, procedures (module, name, sub or function, public, takes
  arguments) and the modules that did not compile.
- `vba.source {module?}` → the source text.
- `vba.run {procedure, caller?, approve?}` runs `Name` or `Module.Name` (a shape's `'Book.xlsm'!Name`
  also works). It is **one undo step and all or nothing**: when the macro fails, the cells,
  formatting, sheets, shapes and charts it changed, and every file it would have written, stay as
  they were, and the error names the module, procedure and line. The result is
  `{procedure, messages: [{title, text}], files, steps}`: what `MsgBox` said, the files written
  and how many statements ran (a runaway loop stops at a step limit). `caller` is what
  `Application.Caller` answers, the name of the shape that was clicked.
- **Approval.** A workbook opened from a file asks first (`approve: true` answers it; the answer
  holds for that project in the session), because a macro can write files and read the
  environment. A workbook created here runs without asking.

What the object model covers: `Application` (`ActiveSheet`, `ThisWorkbook`, `Caller`,
`ScreenUpdating`, `Calculation`, `WorksheetFunction`, `Evaluate`, `Workbooks.Add`, `SaveAs`),
`Sheets`/`Worksheets` (find by name ignoring case and accents, add, delete, activate), `Range`
and `Cells` (values, formulas, `FormulaR1C1`, `Offset`, `Resize`, `End`, `CurrentRegion`, `UsedRange`,
several areas with `Union`, `Intersect` and `Areas`, merge,
fonts, fills, borders, number formats, alignment, sizes, `AutoFit`, copy and paste, sort, clear),
defined names (`Names.Add`, `Names("Rate").RefersTo`, `RefersToRange`, `Visible`, `Delete`, `Range.Name`),
`Shapes` (text boxes, shapes, `OnAction`, `TextFrame2`), charts (`AddChart2`, series, titles,
axes), files (below) and the `xl*` constants. A cell loop
is turned into a few range writes, so a macro that fills thousands of cells one by one stays fast.

**Looks, rules, sorting and charts** (since 0.26.0):

- Colours: `Color`, `ColorIndex`, `ThemeColor` and `TintAndShade` of fonts, fills and sheet tabs, and
  fill patterns. A tint on an RGB colour is written into the colour, as Celdas keeps no tint beside it.
- `FormatConditions`: comparisons, formulas, text, dates, blanks, errors, top and bottom, averages,
  duplicates, colour scales, data bars and icon sets, with their priority and `StopIfTrue`. Icon sets
  18 to 20 (stars, triangles, boxes) are not supported.
- `Validation` (`Add`, `Modify`, `Delete`, its messages and `Value`) and `Range.GoalSeek`.
- `Sort` of a sheet, a table or a filtered list, with several `SortFields`, custom lists and colours,
  and `Range.Sort` (whose first row is data unless `Header:=xlYes`, as in Excel). The sort fields
  last as long as the macro's run.
- `ChartObjects`, `ActiveChart`, `SetSourceData`, `PlotBy`, titles, axes and their scales, legend,
  data labels (for the whole chart), series with their own type or second axis, and the fill and line
  of series and shapes. 3-D and exploded types are drawn as the plain chart; a second axis can't be
  edited, `ChartStyle` above 48 is ignored, and `AddChart2` does not take its data from the selection.

**Tables, filters and sheets** (since 0.25.0):

- `ListObjects`: `Add`, `Name`, `Range`, `DataBodyRange`, `HeaderRowRange`, `TotalsRowRange`,
  `ListRows` and `ListColumns` (`Add`, `Delete`, by index or name, `For Each`), `ShowTotals`,
  `TotalsCalculation`, `TableStyle`, `Resize`, `Unlist`, `Delete`, `Range.ListObject`, and
  `Range("Sales[Total]")`. The header row can't be hidden, and tables come from cells only.
- `Range.AutoFilter Field, Criteria1, Operator, Criteria2`: comparisons and wildcards, two
  criteria with `xlAnd` or `xlOr`, lists (`xlFilterValues`), top and bottom, above and below average,
  fill and font colours, icons (`xlFilterIcon`), the 32 date periods (`xlFilterDynamic`) and dates by year,
  month or day (`Criteria2:=Array(1, "12/23/2026")` with `xlFilterValues`). `AutoFilter.Filters(i)` tells what
  each column is filtered by.
  `Worksheet.AutoFilter`, `AutoFilterMode`, `FilterMode` and `ShowAllData` read and clear it.
- `SpecialCells` finds visible, blank, constant and formula cells and the last cell; copying the visible
  cells of a filtered list or deleting their rows works as in Excel.
- `Worksheet.Visible`, `Copy`, `Move`, `Protect`, `Unprotect`, `Next`, `Previous`, `CodeName`, `Tab.Color`.
  Without `Before` or `After`, `Copy` and `Move` make a new workbook; formulas that read the sheets left behind
  keep their value there, where Excel would link them. The same goes for a sheet that `Before` or `After`
  sends to another open workbook: its styles, tables, objects and the names it uses go with it, and what the
  workbook has already gets a new name (`Sales (2)`, `Table2`). The code behind the sheet stays.
  `Protect UserInterfaceOnly:=True` lets macros edit the sheet until the workbook closes.

**Files** (since 0.31.0). `Open` in every mode (`Input`, `Output`, `Append`, `Binary`, `Random` with
`Len =`), `Print #`, `Write #`, `Input #`, `Line Input #`, `Get`, `Put` (records of a `Type` and arrays
included), `Seek`, `Loc`, `LOF`, `EOF`, `FreeFile`, `Reset`, `Name … As`, `FileCopy`, `FileLen`,
`FileDateTime`, `GetAttr`, `Dir`, `MkDir`, `RmDir` and `Kill`. A file is written whole when it is closed.

**Regular expressions and files.** `CreateObject("VBScript.RegExp")` (or `New RegExp`) runs on
Celdas's own engine, on every system, and stops a pattern that would never end.
`CreateObject("Scripting.FileSystemObject")` reads, writes, copies and deletes files and folders with
the permissions of the person who allowed the macro to run; a text file appears whole when it is closed, and one a failed
macro left open stays as it was. The web version has no files.

**Printing.** In `Print #`, `,` moves to the next 14-character zone, `;` joins, and `Spc(n)` and `Tab(n)` place
the text. In `Debug.Print` a `,` is a tab, and numbers have the space for their sign only between `;`.

**Events.** Procedures behind ThisWorkbook and the sheets run on their own, as in Excel:

| Procedure | Runs when |
|---|---|
| `Workbook_Open`, then `Auto_Open` of a standard module | the workbook opens, once its events are allowed |
| `Workbook_BeforeSave(SaveAsUI, Cancel)`, `Workbook_AfterSave(Success)` | before and after Save and Save As; `Cancel = True` stops the save |
| `Workbook_BeforePrint(Cancel)`, `Workbook_BeforeClose(Cancel)` | before printing, and before the workbook closes or the app quits |
| `Worksheet_BeforeDoubleClick(Target, Cancel)`, `Worksheet_BeforeRightClick` (and the `Workbook_SheetBefore…` forms) | a double or right click on a cell; `Cancel = True` stops the edit or the menu |
| `Worksheet_Calculate`, `Workbook_SheetCalculate(Sh)` | a formula of the sheet has a new result |
| `Worksheet_Change(Target)`, `Workbook_SheetChange(Sh, Target)` | cells are written, by a person, a command or a macro |
| `Worksheet_SelectionChange`, `Workbook_SheetSelectionChange` | the selection moves |
| `Worksheet_Activate`, `Worksheet_Deactivate`, `Workbook_SheetActivate`, `Workbook_SheetDeactivate` | another sheet becomes active |
| `Workbook_NewSheet(Sh)` | a sheet is added |

A class, a form or a module behind a sheet can also declare `Private WithEvents App As Application`, or a
`Workbook` or `Worksheet`, and hear the same events through it: `App_SheetChange`,
`App_WorkbookBeforeSave(Wb, …)`, `App_NewWorkbook`, `Book_NewSheet`, `Sheet_Change`… What a macro does is
heard in every open workbook it reaches; what a person does, only by the project of the workbook they
work in. `WindowActivate` and `WorkbookOpen` are not raised for such a variable.

A write inside a macro runs its handler before the macro's next statement, and
`Application.EnableEvents = False` stops them until a macro sets it back. Undo, Redo and inserting or
deleting rows, columns and cells run `Worksheet_Change` too. A formula that only
recalculates, and a change of format, are not changes. What the handlers of a command do joins the
command's undo step; the command's answer says which ran and what `MsgBox` said (`vbaEvents`).
When a handler fails, everything the handlers of that command changed is put back, the command's
own change stays, and the message names the line. Handlers that keep setting each other off stop
with an error.

- `vba.cellClick {range?, button?: double|right}` runs the click procedures, for the CLI and agents.
- `vba.enableEvents {approve?}` lets the events of a workbook opened from a file run, and runs
  `Workbook_Open` and `Auto_Open` once. The window asks this when such a workbook has any event
  procedure (Enter doesn't answer it). It is an approval of its own: allowing one macro to run doesn't turn events on, and a
  change to the code ends it. `vba.list` lists the handlers and says whether they are on. A
  workbook created here doesn't ask.

**Editing.** Visual Basic (Alt+F11, or Automate › Macros › Edit on a VBA procedure) opens the VBA
editor in place of the ribbon and the sheet, drawn in the Nodalia Design Language: a toolbar with
Save, Format Module, Find and Replace, Run and the debugger buttons; a project explorer (standard
modules, classes, the workbook and sheet modules) with an outline of the module's procedures; one
tab per open module; and a bottom panel with Problems, Immediate, Locals, Watch, Call Stack and
Output. The code editor has VBA highlighting, line numbers, a breakpoint gutter, current-line and
paused-line marks, inline errors and warnings while you type, suggestions with documentation and
a signature hint for the call you are typing, hover cards, Go to Definition (F12), Find and Replace
(Ctrl+F, Ctrl+H, F3) and Format Module (Ctrl+Shift+F, indents blocks and normalizes keyword case).
A workbook without a VBA project shows a welcome page that creates one (`vba.create {code?}`) with a
starter module, or records a macro.

- **ThisWorkbook and the sheets.** A new project (`vba.create`) starts as an Excel one does: the
  code behind `ThisWorkbook` and behind each sheet (named by the sheet's *code name*, `Sheet1`,
  `Sheet2`…, which stays when the sheet is renamed or moved; it is read from and saved to the
  file's `codeName`) and `Module1`. In the explorer they are under "Workbook and Sheets", with the
  sheet's current name beside the code name; they can be edited but not removed. In a macro,
  `Sheet1.Range("A1")` reaches a sheet by its code name, `ThisWorkbook` the workbook, and `Me` the
  object behind the module a procedure is in, so a `Sub` in a sheet's module that says
  `Me.Range("B2").Value = 1` writes to that sheet whichever one is active. Run it as
  `Sheet1.Name`. A copied sheet has no code name until the project gives it one.
- `vba.save {module, code}` rewrites the project's `vbaProject.bin` (the MS-OVBA streams of the
  edited modules are recompressed and the compiled caches are dropped so Excel recompiles from
  source; every other stream of the file stays byte for byte), as one undo step; the next run asks
  for approval again because the code changed. `vba.remove` deletes a standard or class module.
- `vba.analyze`, `vba.complete`, `vba.hover`, `vba.occurrences` and `vba.format` are the editor's
  language services: they tolerate code that does not compile, so the editor can help while you type.
- `vba.immediate {text}` runs one line in the workbook with the project's names; `? expr` prints a
  value.
- `vba.debug {action: start|step|state|immediate|stop, ...}` debugs a procedure: Step Into (F8),
  Step Over (Shift+F8), Step Out (Ctrl+Shift+F8), Continue (F5), breakpoints (F9) and watches. A
  paused macro shows its call stack, its locals and the watches, and the Immediate window runs in
  the paused procedure. The workbook is locked while a macro is paused; Stop keeps or discards what
  it did (one undo step). Errors of `vba.run` and `vba.immediate` name the line as the editor counts
  it.

The **Macros** dialog (Alt+F8) lists Celdas macros, Automate scripts and VBA procedures with their
kind; Run, Step Into (a VBA procedure opens the editor paused before its first statement), Edit,
New VBA Macro (adds an empty `Sub` to the project, creating the project when the workbook has none),
Create, Delete and Options.

**Spanish.** The editor speaks the interface language: the descriptions of suggestions, signatures
and hover cards, and the messages of the syntax checks (`Syntax error: …`, "Block not closed", "is
not defined"…) come out in Spanish when the interface is Spanish; the code, the names of the
object model and the commands stay in English, as in Excel's editor.

**Macros that ask** (since 0.31.0). In the window `MsgBox`, `InputBox`, `Application.InputBox`,
`GetOpenFilename`, `GetSaveAsFilename` and `FileDialog` put a box on the screen, and the macro goes
on with what the person answers: a macro can delete rows only after "Yes", or ask for a range that
is picked on the sheet. While it waits, the sheet shows what the macro has done so far. **Stop
Macro** ends it and puts everything back.

- `vba.run {ask: true}` does the same without a window. The result is
  `{asking: {kind, title, text, buttons, default…}}` when the macro waits; `vba.answer {answer}` or
  `vba.answer {stop: true}` answers it. Without `ask`, the CLI, MCP and the control channel take
  the default answer at once, as before, so an unattended run never waits.
- To go on, Celdas puts back what the macro did and runs it again from its first statement with the
  answers given so far. The clock, `Rnd` and what it read from files are remembered, so it reaches the
  same point. The whole run is still one undo step.

**Later, on a key, from a button** (since 0.31.0).

- `Application.OnTime` runs a procedure at a time, once (it can schedule itself again), and
  `Schedule:=False` with the same time and name takes it off the list. In the window it waits until
  no cell is being edited and no box is open; past `LatestTime` it is dropped.
- `Application.OnKey` gives a key another job (`"^k"`, `"+{F4}"`, `"{DEL}"`), none (`""`), or its own
  back (no procedure). It is for the sheet: what is typed in a cell or a box stays there.
- `Application.CommandBars` adds buttons and menus. Those of `"Cell"`, `"Row"`, `"Column"`, `"Ply"`
  and `"List Range Popup"` show in the context menus, at their `Before` place, and `Enabled = False`
  turns the menu off. Those of `"Worksheet Menu Bar"`, `"Standard"`, `"Formatting"` and of the
  toolbars a macro makes show in an **Add-ins** tab that is there while it has any. A bar made with
  `msoBarPopup` opens with `ShowPopup`. `ActionControl` is the button that was clicked, and
  `ExecuteMso` does what about 40 ribbon buttons do.
- They last while the workbook that set them is open, and a macro they run needs the same approval
  as any other. `vba.list` lists them, and `vba.trigger` runs one without a window: `{}` for the next
  due, `{key}` or `{control}`. The CLI and MCP have no clock of their own.

Limits: the application's own entries are not in `Controls`, so a macro can't hide or move one;
a button is `msoControlButton` or `msoControlPopup` (no boxes to type in); `FaceId` is kept but Celdas
draws its own icon; `Execute` fails. Custom ribbon XML (`customUI`) is not read. Not compared with Excel.

**Cells as values.** `Range("A1") = 1`, `Cells(1, 1) = 1`, `ActiveCell = 1`, `rng.Offset(1) = x` and
`[A1] = 1` write to the cells, as with `.Value`. Until 0.31.0 they did nothing and said nothing. `[A1]`,
`[SUM(A1:A3)]` and `sheet.[Total]` read through `Evaluate`. Giving a value to a property that can only
be read is an error now.

**Variables that stay.** Module and `Static` variables keep their value between one macro and the
next, and between events, until the code changes, `End` runs, a macro fails or the workbook closes.

**The language.** The interpreter covers modules, document modules and class modules:

- `Sub`, `Function` and `Property Get/Let/Set` with `ByRef` (the default) and `ByVal`, `Optional` with
  defaults, `ParamArray` and named arguments. An argument in brackets (`Save (total)`) goes by value.
- `Type`, `Enum`, `Const`, `Static`, fixed and dynamic arrays with their own bounds, `ReDim Preserve`,
  `Erase`, `Option Base`, `Option Compare` and `Option Explicit`, `LSet`, `RSet`, the `Mid` statement.
- `GoTo`, `GoSub … Return`, `On … GoTo`, `On … GoSub`, line numbers and labels, `On Error` with
  `Resume`, `Resume Next` and `Resume label`, `Err` and `Erl`. An error inside an active handler goes
  to the caller, as the language says.
- Class modules: `New`, `As New`, `Class_Initialize` and `Class_Terminate` (when the last reference
  goes), `Event`, `RaiseEvent` and `WithEvents`, `Implements`, `TypeOf … Is`, default members,
  `NewEnum` for `For Each`, `CallByName`. Calls and references are bounded, so endless recursion is
  error 28 and not a crash.
- Integer types overflow (error 6) and round to even; `Currency` keeps four decimals; dates and
  amounts written into a General cell bring their number format.
- The financial functions (`Pmt`, `FV`, `PV`, `NPer`, `Rate`, `IPmt`, `PPmt`, `NPV`, `IRR`, `MIRR`,
  `SLN`, `SYD`, `DDB`), `Filter`, `Switch`, `Partition`, `DatePart`, `FormatCurrency`, `FormatDateTime`…

Limits of the language: `Decimal` is kept as a Double; a call through an interface finds the public member of the same name
first; `Range.Value` of a currency cell reads as a Double. The behaviour follows the public language
specification and is checked by tests, not by comparing with Excel.

### UserForms

A form that a workbook brings is read from its designer streams (MS-OFORMS) and shown in a window
of its own by `Show`: labels, text boxes, combo and list boxes, check boxes, options, toggles,
buttons, frames, tab strips, pages, scroll bars, spin buttons and pictures, with their place, font,
colours and Tab order. Its code runs with `Initialize`, `Activate`, `QueryClose`, `Terminate`,
`Click`, `DblClick`, `Change`, `Enter`, `Exit`, `BeforeUpdate`, `AfterUpdate`, `KeyDown`,
`KeyPress`, `KeyUp`, `SpinUp`, `SpinDown` and `Scroll`; `Load`, `Unload`, `Hide`, `UserForms`,
`Controls.Add`, `RowSource` and `ControlSource` work too. Enter is the default button and Escape the
cancel one.

`vba.run {"ask": true}` gives a form as `asking` with `kind: "form"` and its controls, and
`vba.answer` takes what was done in it: one action or a list of `{"set": name, "value": …}`,
`{"click": name}`, `{"dblclick": name}`, `{"focus": name}`, `{"spin": name, "up": true}`, keys, and
`{"close": true}`. Without `ask`, a macro that shows a form fails and changes nothing.

Limits: Celdas has no form designer, so a form is made in Excel and only its code is edited here;
its design is kept byte for byte. A modeless form (`vbModeless`) keeps the workbook locked while it
is open. The code can't cancel a key in `KeyDown` (it can in `KeyPress`). Accelerator keys, special
effects and zoom are kept and not drawn, and ActiveX controls from other makers show as an empty
box. The order of events follows the documentation and was not compared with Excel.

### PivotTables

`PivotCaches.Create(…).CreatePivotTable`, `PivotTableWizard` and `PivotTables.Add` make a PivotTable
from a range, a table or a name, written as a `Range`, in A1 or in R1C1. A macro that Excel's
recorder writes runs as it is, its block of settings included. From there:

- fields: `Orientation`, `Position`, `AddFields`, `AddDataField`, `Function`, `Calculation`,
  `NumberFormat`, `Caption` of a value, `CalculatedFields.Add`, `DataPivotField`;
- items: `PivotItems(…).Visible`, `ShowDetail`, `CurrentPage`, `ClearAllFilters`, `AutoSort` by the
  label or by a value;
- layout: `RowAxisLayout`, `RepeatAllLabels`, `Subtotals(1)` per field, `SubtotalLocation`, grand
  totals, `TableStyle2`;
- data: `RefreshTable`, `PivotCache.Refresh`, `RefreshAll`, `ChangePivotCache`, `GetPivotData` and the
  ranges of the report (`TableRange1`, `TableRange2`, `DataBodyRange`, `RowRange`, `ColumnRange`,
  `PageRange`). `TableRange2.Clear` deletes the PivotTable.

With `Application.DisplayAlerts = False` a report that grows takes the cells it needs, as in Excel;
otherwise the macro stops with an error and changes nothing. A setting that Celdas doesn't have
(`NullString`, `MergeLabels`…) is accepted with Excel's default and fails with another value, so a
macro never believes it did something it didn't. Settings that only concern Excel's window or cache
are remembered while the macro runs and not saved.

Limits: a row or column field keeps its header as its name (`Caption` changes only values),
`PivotFilters`, `AutoShow` (top 10), `Range.Group` on the report's dates, `PivotSelect` of a part,
`DataRange` of a row or column field, subtotals other than the automatic one, a layout per field and
sources outside the workbook are missing. A PivotChart is made from the window, not from a macro.
Not compared with Excel.

### Worksheet functions

`WorksheetFunction.Match(…)` stops the macro when the function gives an error, and
`Application.Match(…)` gives the error back for `IsError`, as in Excel. Names with a dot are written
with an underscore (`Norm_Dist`, `StDev_P`).

Not covered: ActiveX and form-control events on the sheet and most built-in Excel
dialogs. A procedure that uses one fails with an error naming it, and changes nothing. The
project a new workbook gets is written by Celdas and has not been checked against a copy of Excel
here; Excel may offer to repair a project it does not like, and the code in it is kept.

In the window, **Macros** lists the public `Sub`s without arguments beside Celdas macros and
scripts (marked "VBA"); Run asks for approval when the workbook came from a file, shows
`MsgBox` and the other questions, and a click on a shape with a macro assigned runs it (Ctrl/Cmd+click selects the
shape instead).

`CELDAS_TURBO_XLSM=/path/book.xlsm cargo test -p celdas-engine --lib a_real_workbook` runs a real
workbook's macros and compares every number with what Excel left in the file; the synthetic
suite in `crates/engine/src/vba/tests.rs` covers the same ground without a file.

## Measured on real workbooks (2026-12-10)

Thirteen openly licensed `.xlsm` files (Apache POI test data, 21 modules, 66 argument-less Subs)
all parse with no errors. They were analysed statically, not run: running a third-party macro
needs the approval Celdas asks for, and it is not bypassed in tests. Analysis flagged
unsupported names, now partly closed: the `xl*` constants (about 330 added), `Range.Find`, the
`Hidden` getter, unqualified `WorksheetFunction`/`Evaluate`/`Calculation`, `Public a, b As T`, and
undeclared variables in modules without `Option Explicit`. A 49-idiom probe of common macro
patterns went from 30 to the idioms listed in `crates/engine/src/vba/tests.rs`. Still missing:
Excel 4 macro sheets. Full 1:1 VBA is
not reached. Since 0.21.0 `Application.Run "Name", args` (also `Module.Name` and `'Book.xlsm'!Name`) calls a
procedure of the project by name and returns its value. Since 0.22.0 events, `Union`/`Intersect`/`Areas`,
`Names` and R1C1 formulas work, and the built-in constants of `MsgBox`, `Weekday` and `VarType` have
Excel's values (`vbYes` is 6; some were wrong before, so `If MsgBox(…) = vbYes` never held). Since
0.26.0 added conditional formats, validation, sorting, chart objects and more events. 0.25.0 `ListObjects`, filters with criteria, `SpecialCells`, sheet copying and protection, RegExp and
FileSystemObject work. Since 0.31.0 `MsgBox`, `InputBox` and the file dialogs ask in the window,
and UserForms open and run. Since 0.32.0 `OnTime`, `OnKey` and `CommandBars` work, and a value given to
a range without `.Value` is written.
