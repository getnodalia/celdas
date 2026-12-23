// SPDX-License-Identifier: MIT OR Apache-2.0
//! UserForms: a scripted person in front of forms that VBA code shows.

use std::collections::VecDeque;

use celdas_vba::forms::{Control, ControlKind, Design, FormAction, FormView, Input};
use celdas_vba::{CallArg, Host, ModuleKind, NoHost, Obj, Project, SourceModule, Value, VbError, Vm};

/// Answers each showing of a form with the next list of actions, and keeps what it saw.
#[derive(Default)]
struct Person {
    script: VecDeque<Vec<FormAction>>,
    seen: Vec<FormView>,
}

impl Host for Person {
    fn member(&mut self, _: &Obj, name: &str, _: &[CallArg], _: Option<Value>) -> Result<Value, VbError> {
        Err(VbError::new(438, name.to_string()))
    }
    fn global(&mut self, _: &str, _: &[CallArg], _: Option<Value>) -> Result<Option<Value>, VbError> {
        Ok(None)
    }
    fn shows_forms(&self) -> bool {
        true
    }
    fn show_form(&mut self, form: &FormView) -> Result<Vec<FormAction>, VbError> {
        self.seen.push(form.clone());
        self.script.pop_front().ok_or_else(|| VbError::new(1, "nobody answers any more"))
    }
}

fn control(kind: ControlKind, name: &str) -> Control {
    Control { parent: Some(0), ..Control::new(kind, name) }
}

fn design(controls: Vec<Control>) -> Design {
    let mut d = Design::new("Ask", "A question", 200.0, 120.0);
    for (i, mut c) in controls.into_iter().enumerate() {
        c.tab_index = i32::try_from(i).unwrap();
        d.controls.push(c);
    }
    d
}

fn project(module: &str, form: &str, controls: Vec<Control>) -> Project {
    let code = format!(
        "Attribute VB_Name = \"Ask\"\nAttribute VB_Base = \"0{{AAAAAAAA-0000-0000-0000-000000000000}}{{BBBBBBBB-0000-0000-0000-000000000000}}\"\nAttribute VB_PredeclaredId = True\nOption Explicit\n{form}"
    );
    Project::from_sources(vec![
        SourceModule { name: "Module1".into(), kind: ModuleKind::Standard, source: module.into() },
        SourceModule { name: "Ask".into(), kind: ModuleKind::Class, source: code },
    ])
    .with_forms(vec![design(controls)])
}

fn run(p: &Project, script: Vec<Vec<FormAction>>) -> (Result<Value, VbError>, Vec<String>, Vec<FormView>) {
    let mut person = Person { script: script.into(), seen: Vec::new() };
    let mut vm = Vm::new(p, &mut person);
    let r = vm.run("Main", vec![]);
    let debug = vm.debug.clone();
    drop(vm);
    (r, debug, person.seen)
}

fn text(c: &str, t: &str) -> FormAction {
    FormAction::Set(c.into(), Input::Text(t.into()))
}

fn click(c: &str) -> FormAction {
    FormAction::Click(c.into())
}

#[test]
fn a_form_is_filled_in_and_read_after_it_hides() {
    let p = project(
        "Sub Main()\n Ask.Caption = \"Name?\"\n Ask.Show\n Debug.Print Ask.txtName.Text; Ask.chk.Value; Ask.cbo.ListIndex\n Unload Ask\n Debug.Print \"[\" & Ask.txtName & \"]\"\nEnd Sub\n",
        "Private Sub UserForm_Initialize()\n Debug.Print \"init\"\n cbo.AddItem \"One\"\n cbo.AddItem \"Two\"\nEnd Sub\nPrivate Sub UserForm_Terminate()\n Debug.Print \"end\"\nEnd Sub\nPrivate Sub cmdOK_Click()\n If txtName = \"\" Then Exit Sub\n Me.Hide\nEnd Sub\n",
        vec![
            control(ControlKind::TextBox, "txtName"),
            control(ControlKind::CheckBox, "chk"),
            control(ControlKind::ComboBox, "cbo"),
            control(ControlKind::CommandButton, "cmdOK"),
        ],
    );
    let (r, debug, seen) = run(
        &p,
        vec![
            vec![click("cmdOK")],
            vec![
                text("txtName", "Ada"),
                FormAction::Set("chk".into(), Input::Flag(true)),
                FormAction::Set("cbo".into(), Input::Number(1)),
                click("cmdOK"),
            ],
        ],
    );
    r.unwrap();
    assert_eq!(debug, ["init", "AdaTrue 1 ", "end", "init", "[]"]);
    assert_eq!(seen.len(), 2);
    assert_eq!((seen[0].controls[0].control.caption.as_str(), seen[0].focus), ("Name?", Some(1)));
    assert_eq!(seen[0].controls[3].shown.rows, [["One"], ["Two"]]);
    assert_eq!(seen[0].controls[4].events, ["click"]);
    assert!(seen[0].controls[1].events.is_empty());
}

#[test]
fn events_come_in_the_order_of_the_controls_and_exit_can_keep_the_focus() {
    let p = project(
        "Sub Main()\n Ask.Show\nEnd Sub\n",
        "Private Sub a_Enter()\n Debug.Print \"a in\"\nEnd Sub\nPrivate Sub a_Change()\n Debug.Print \"a=\" & a.Text\nEnd Sub\nPrivate Sub a_BeforeUpdate(ByVal Cancel As MSForms.ReturnBoolean)\n Debug.Print \"before\"\nEnd Sub\nPrivate Sub a_AfterUpdate()\n Debug.Print \"after\"\nEnd Sub\nPrivate Sub a_Exit(ByVal Cancel As MSForms.ReturnBoolean)\n Debug.Print \"a out\"\n If Not IsNumeric(a.Value) Then Cancel = True\nEnd Sub\nPrivate Sub b_Enter()\n Debug.Print \"b in\"\nEnd Sub\nPrivate Sub ok_Click()\n Unload Me\nEnd Sub\n",
        vec![control(ControlKind::TextBox, "a"), control(ControlKind::TextBox, "b"), control(ControlKind::CommandButton, "ok")],
    );
    let (r, debug, _) = run(
        &p,
        vec![
            vec![text("a", "x"), FormAction::Focus("b".into()), click("ok")],
            vec![text("a", "5"), FormAction::Focus("b".into())],
            vec![click("ok")],
        ],
    );
    r.unwrap();
    assert_eq!(debug, ["a in", "a=x", "before", "after", "a out", "a=5", "before", "after", "a out", "b in"]);
}

#[test]
fn a_key_can_be_refused_or_changed() {
    let p = project(
        "Sub Main()\n Ask.Show\n Debug.Print Ask.t.Text\nEnd Sub\n",
        "Private Sub t_KeyPress(ByVal KeyAscii As MSForms.ReturnInteger)\n Select Case KeyAscii\n Case 48 To 57\n Case Asc(\"a\"): KeyAscii = Asc(\"A\")\n Case Else: KeyAscii = 0\n End Select\nEnd Sub\nPrivate Sub ok_Click()\n Hide\nEnd Sub\n",
        vec![control(ControlKind::TextBox, "t"), control(ControlKind::CommandButton, "ok")],
    );
    let key = |c, at| FormAction::KeyPress("t".into(), c, at);
    let (r, debug, seen) = run(&p, vec![vec![key('1', (0, 0)), key('x', (1, 0)), key('2', (1, 0)), key('a', (1, 1))], vec![click("ok")]]);
    r.unwrap();
    assert_eq!(debug, ["1A"]);
    assert_eq!(seen[1].controls[1].shown.sel, (2, 0));
}

#[test]
fn the_close_button_asks_first() {
    let p = project(
        "Sub Main()\n Ask.Show\n Debug.Print UserForms.Count\nEnd Sub\n",
        "Private n As Integer\nPrivate Sub UserForm_QueryClose(Cancel As Integer, CloseMode As Integer)\n n = n + 1\n Debug.Print CloseMode\n If CloseMode = vbFormControlMenu And n = 1 Then Cancel = True\nEnd Sub\n",
        vec![],
    );
    let (r, debug, seen) = run(&p, vec![vec![FormAction::Close], vec![FormAction::Close]]);
    r.unwrap();
    assert_eq!(debug, ["0", "0", "0"]);
    assert_eq!(seen.len(), 2);
}

#[test]
fn options_of_a_group_go_off_and_lists_give_their_columns() {
    let p = project(
        "Sub Main()\n Dim v(1, 1)\n v(0, 0) = \"a\": v(0, 1) = 10: v(1, 0) = \"b\": v(1, 1) = 20\n With Ask\n .l.ColumnCount = 2\n .l.BoundColumn = 2\n .l.List = v\n .l.ListIndex = 1\n Debug.Print .l.Value; .l.Text; .l.List(0, 1); .l.Column(0); .l.ListCount\n .y.Value = True\n Debug.Print .x.Value; .y.Value\n .l.RemoveItem 1\n Debug.Print .l.ListIndex; IsNull(.l.Value)\n .n.Max = 5\n .n = 5\n Debug.Print .n.Value\n End With\nEnd Sub\n",
        "Private Sub x_Change()\n Debug.Print \"x \" & x\nEnd Sub\nPrivate Sub y_Click()\n Debug.Print \"y clicked\"\nEnd Sub\nPrivate Sub l_Click()\n Debug.Print \"l clicked\"\nEnd Sub\n",
        vec![
            control(ControlKind::ListBox, "l"),
            Control { value: "1".into(), ..control(ControlKind::OptionButton, "x") },
            control(ControlKind::OptionButton, "y"),
            control(ControlKind::SpinButton, "n"),
        ],
    );
    let (r, debug, _) = run(&p, vec![]);
    r.unwrap();
    assert_eq!(debug, ["l clicked", " 20 b 10 b 2 ", "x False", "y clicked", "FalseTrue", "-1 True", "5"]);
}

#[test]
fn controls_are_gone_through_added_and_heard_by_a_class() {
    let module = "Sub Main()\n Dim c As Control, h As New Hears\n For Each c In Ask.Controls\n If TypeOf c Is MSForms.TextBox Then c.Value = c.Name & TypeName(c)\n Next\n Debug.Print Ask.Controls(\"T1\"); Ask.Controls.Count\n Set h.B = Ask.Controls.Add(\"Forms.CommandButton.1\", \"extra\", True)\n h.B.Caption = \"More\"\n h.B.Move 1, 2, 30, 40\n Ask.Show\nEnd Sub\n";
    let mut p = project(
        module,
        "Private Sub UserForm_Click()\n Unload Me\nEnd Sub\n",
        vec![control(ControlKind::TextBox, "T1"), control(ControlKind::Label, "L")],
    );
    let mut sources: Vec<SourceModule> =
        p.modules.iter().map(|m| SourceModule { name: m.name.clone(), kind: m.kind, source: m.source.clone() }).collect();
    sources.push(SourceModule {
        name: "Hears".into(),
        kind: ModuleKind::Class,
        source: "Public WithEvents B As MSForms.CommandButton\nPrivate Sub B_Click()\n Debug.Print B.Caption & B.Width & B.Parent.Name\nEnd Sub\n"
            .into(),
    });
    p = Project::from_sources(sources).with_forms(p.forms);
    let (r, debug, seen) = run(&p, vec![vec![click("extra")], vec![click("UserForm")]]);
    r.unwrap();
    assert_eq!(debug, ["T1TextBox 2 ", "More30Ask"]);
    assert_eq!((seen[0].controls[3].control.name.as_str(), seen[0].controls[3].events.as_slice()), ("extra", &["click"][..]));
}

#[test]
fn a_form_left_open_goes_on_after_the_macro() {
    let p = project(
        "Sub Main()\n Ask.Show vbModeless\n Debug.Print \"went on\"; Ask.Visible\nEnd Sub\n",
        "Private Sub ok_Click()\n Debug.Print \"ok\"\n Unload Me\nEnd Sub\n",
        vec![control(ControlKind::CommandButton, "ok")],
    );
    let (r, debug, _) = run(&p, vec![vec![click("ok")]]);
    r.unwrap();
    assert_eq!(debug, ["went onTrue", "ok"]);
    // With nobody there the macro ends all the same, and a modal form says what is missing.
    let mut host = NoHost;
    Vm::new(&p, &mut host).run("Main", vec![]).unwrap();
    let p = project("Sub Main()\n Ask.Show\nEnd Sub\n", "", vec![]);
    let e = Vm::new(&p, &mut host).run("Main", vec![]).unwrap_err();
    assert!(e.description.contains("needs somebody to answer"), "{e}");
}

#[test]
fn what_cannot_be_used_does_nothing_and_what_does_not_fit_is_an_error() {
    let p = project(
        "Sub Main()\n Ask.a.Enabled = False\n Ask.Show\n On Error Resume Next\n Ask.nothere.Value = 1\n Debug.Print Err.Number\n Err.Clear\n Ask.c.ListIndex = 7\n Debug.Print Err.Number\n Err.Clear\n Ask.c.Style = fmStyleDropDownList\n Ask.c.Value = \"zz\"\n Debug.Print Err.Number\n Ask.Left = 3\n Debug.Print Left(\"abc\", 2)\nEnd Sub\n",
        "Private Sub a_Click()\n Debug.Print \"never\"\nEnd Sub\nPrivate Sub UserForm_Click()\n Caption = Left(\"xyz\", 1)\n Debug.Print Me.Caption\n Hide\nEnd Sub\n",
        vec![control(ControlKind::CommandButton, "a"), control(ControlKind::ComboBox, "c")],
    );
    let (r, debug, seen) = run(&p, vec![vec![click("a"), click("UserForm")], vec![click("UserForm")]]);
    r.unwrap();
    assert_eq!(debug, ["x", "438", "380", "380", "ab"]);
    assert!(!seen[0].controls[1].usable);
}

#[test]
fn variables_kept_between_macros_keep_the_form_and_a_copy_is_its_own() {
    let p = project(
        "Sub Main()\n Load Ask\n Ask.a.Text = Ask.a.Text & \"+\"\n Debug.Print Ask.a.Text\nEnd Sub\n",
        "",
        vec![control(ControlKind::TextBox, "a")],
    );
    let mut host = NoHost;
    let mut vm = Vm::new(&p, &mut host);
    vm.run("Main", vec![]).unwrap();
    let memory = vm.into_memory();
    let copy = memory.snapshot();
    for (m, n) in [(copy, 2), (memory, 2)] {
        let mut vm = Vm::new(&p, &mut host);
        vm.remember(m);
        vm.run("Main", vec![]).unwrap();
        assert_eq!(vm.debug, ["+".repeat(n)]);
    }
}
