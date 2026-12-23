//! Classes of the project: `New`, members, events, interfaces and the life of their objects.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use celdas_vba::{ModuleKind, NoHost, Project, SourceModule, Vm};

/// Runs `Main` of a standard module beside `classes` and returns what it printed.
fn run(classes: &[(&str, &str)], main: &str) -> String {
    try_run(classes, main).unwrap_or_else(|e| panic!("{e}"))
}

fn try_run(classes: &[(&str, &str)], main: &str) -> Result<String, String> {
    let mut modules = vec![SourceModule { name: "Module1".into(), kind: ModuleKind::Standard, source: main.into() }];
    for (name, source) in classes {
        modules.push(SourceModule { name: (*name).into(), kind: ModuleKind::Class, source: (*source).into() });
    }
    let p = Project::from_sources(modules);
    let mut host = NoHost;
    let mut vm = Vm::new(&p, &mut host);
    vm.set_max_steps(200_000);
    match vm.run("Main", Vec::new()) {
        Ok(_) => Ok(vm.debug.join("|")),
        Err(e) => Err(format!("{e} after {}", vm.debug.join("|"))),
    }
}

const PERSON: &str = "Private mName As String\nPublic Age As Integer\nPrivate Sub Class_Initialize()\nmName = \"nobody\"\nEnd Sub\nProperty Get Name() As String\nName = mName\nEnd Property\nProperty Let Name(ByVal v As String)\nmName = UCase(v)\nEnd Property\nFunction Older(Optional n As Integer = 1) As Integer\nAge = Age + n\nOlder = Age\nEnd Function\nFunction Itself() As Person\nSet Itself = Me\nEnd Function";

#[test]
fn an_object_has_its_own_variables_and_runs_its_procedures() {
    let out = run(
        &[("Person", PERSON)],
        "Sub Main()\nDim a As Person, b As New Person\nSet a = New Person\nDebug.Print a.Name\na.Name = \"ana\"\na.Age = 30\nDebug.Print a.Name, b.Name, a.Older, a.Older(5), a.Itself.Age\nDebug.Print TypeName(a), TypeOf a Is Person, a Is a.Itself, a Is b\nWith b\n.Name = \"bo\"\n.Age = .Age + 2\nDebug.Print .Name & .Age\nEnd With\nSet b = Nothing\nDebug.Print b.Name\nEnd Sub",
    );
    assert_eq!(out, "nobody|ANA\tnobody\t31\t36\t36|Person\tTrue\tTrue\tFalse|BO2|nobody");
}

#[test]
fn private_members_and_unset_objects_are_errors() {
    let e = try_run(&[("Person", PERSON)], "Sub Main()\nDim a As New Person\nDebug.Print a.mName\nEnd Sub").unwrap_err();
    assert!(e.contains("438"), "{e}");
    let e = try_run(&[("Person", PERSON)], "Sub Main()\nDim a As Person\nDebug.Print a.Name\nEnd Sub").unwrap_err();
    assert!(e.contains("91"), "{e}");
    let e = try_run(&[("Person", PERSON), ("Other", "Public X")], "Sub Main()\nDim a As Person\nSet a = New Other\nEnd Sub").unwrap_err();
    assert!(e.contains("13"), "{e}");
}

#[test]
fn events_reach_the_object_that_listens() {
    let out = run(
        &[
            (
                "Button",
                "Public Event Click(ByVal n As Long, Cancel As Boolean)\nPublic Function Press(n) As Boolean\nDim c As Boolean\nRaiseEvent Click(n, c)\nPress = c\nEnd Function",
            ),
            (
                "Form",
                "Private WithEvents btn As Button\nPublic Seen As Long\nPublic Sub Listen(b As Button)\nSet btn = b\nEnd Sub\nPrivate Sub btn_Click(ByVal n As Long, Cancel As Boolean)\nSeen = Seen + n\nCancel = n > 5\nEnd Sub",
            ),
        ],
        "Sub Main()\nDim b As New Button, f As New Form, g As New Form\nDebug.Print b.Press(1)\nf.Listen b\ng.Listen b\nDebug.Print b.Press(3), b.Press(7)\nDebug.Print f.Seen, g.Seen\ng.Listen Nothing\nb.Press 1\nDebug.Print f.Seen, g.Seen\nEnd Sub",
    );
    assert_eq!(out, "False|False\tTrue|10\t10|11\t10");
}

#[test]
fn an_object_ends_when_nothing_holds_it() {
    let class = "Public Id As Integer\nPrivate Sub Class_Terminate()\nDebug.Print \"bye \" & Id\nEnd Sub";
    let out = run(
        &[("Thing", class)],
        "Sub Local()\nDim t As New Thing\nt.Id = 1\nDebug.Print \"in\"\nEnd Sub\nSub Main()\nLocal\nDebug.Print \"after\"\nDim a As Thing, b As Thing\nSet a = New Thing\na.Id = 2\nSet b = a\nSet a = Nothing\nDebug.Print \"held\"\nSet b = Nothing\nDim c As New Collection\nSet a = New Thing\na.Id = 3\nc.Add a\nSet a = Nothing\nc.Remove 1\nDebug.Print \"end\"\nEnd Sub",
    );
    assert_eq!(out, "in|bye 1|after|held|bye 2|bye 3|end");
}

#[test]
fn interfaces_are_other_classes() {
    let out = run(
        &[
            ("Shape", "Public Function Area() As Double\nEnd Function\nPublic Property Get Sides() As Long\nEnd Property"),
            (
                "Square",
                "Implements Shape\nPublic W As Double\nPrivate Function Shape_Area() As Double\nShape_Area = W * W\nEnd Function\nPrivate Property Get Shape_Sides() As Long\nShape_Sides = 4\nEnd Property",
            ),
        ],
        "Sub Main()\nDim s As Shape, q As New Square\nq.W = 3\nSet s = q\nDebug.Print s.Area, s.Sides, TypeOf s Is Shape, TypeOf q Is Square, TypeName(s)\nEnd Sub",
    );
    assert_eq!(out, "9\t4\tTrue\tTrue\tSquare");
}

#[test]
fn a_class_can_be_a_collection_of_its_own() {
    let bag = "Private items As Collection\nPrivate Sub Class_Initialize()\nSet items = New Collection\nEnd Sub\nPublic Sub Add(v)\nitems.Add v\nEnd Sub\nPublic Property Get Item(i) As Variant\nAttribute Item.VB_UserMemId = 0\nItem = items(i)\nEnd Property\nPublic Property Get NewEnum() As IUnknown\nAttribute NewEnum.VB_UserMemId = -4\nSet NewEnum = items.[_NewEnum]\nEnd Property";
    let out = run(
        &[("Bag", bag)],
        "Sub Main()\nDim b As New Bag, v\nb.Add 5\nb.Add 7\nFor Each v In b\nDebug.Print v\nNext\nDebug.Print b(2), b.Item(1)\nEnd Sub",
    );
    assert_eq!(out, "5|7|7\t5");
}

#[test]
fn properties_take_indexes_and_objects() {
    let class = "Private vals(1 To 3) As Long\nPrivate held As Object\nProperty Get V(i As Long) As Long\nV = vals(i)\nEnd Property\nProperty Let V(i As Long, x As Long)\nvals(i) = x\nEnd Property\nProperty Set Child(o As Object)\nSet held = o\nEnd Property\nProperty Get Child() As Object\nSet Child = held\nEnd Property\nSub Swap(a, b)\nDim t\nt = a\na = b\nb = t\nEnd Sub";
    let out = run(
        &[("Box", class)],
        "Sub Main()\nDim b As New Box, x, y\nb.V(2) = 9\nb.V(3) = b.V(2) + 1\nDebug.Print b.V(1), b.V(2), b.V(3)\nSet b.Child = New Collection\nb.Child.Add 4\nDebug.Print b.Child.Count, b.Child(1)\nx = 1: y = 2\nb.Swap x, y\nDebug.Print x, y\nDebug.Print CallByName(b, \"V\", vbGet, 2)\nCallByName b, \"V\", vbLet, 2, 5\nDebug.Print b.V(2)\nEnd Sub",
    );
    assert_eq!(out, "0\t9\t10|1\t4|2\t1|9|5");
}

#[test]
fn objects_that_hold_each_other_and_deep_chains_do_not_crash() {
    let node = "Public Nxt As Node\nPublic N As Long";
    let out = run(
        &[("Node", node)],
        "Sub Main()\nDim a As New Node, b As New Node\nSet a.Nxt = b\nSet b.Nxt = a\nDebug.Print a.Nxt.Nxt Is a\nDim h As Node, t As Node, i\nFor i = 1 To 20000\nSet t = New Node\nt.N = i\nSet t.Nxt = h\nSet h = t\nNext\nDebug.Print h.N, h.Nxt.N\nSet h = Nothing\nSet t = Nothing\nDebug.Print \"ok\"\nEnd Sub",
    );
    assert_eq!(out, "True|20000\t19999|ok");
}

#[test]
fn a_class_that_makes_itself_without_end_is_stopped() {
    let e = try_run(
        &[("Loop1", "Private o As Loop1\nPrivate Sub Class_Initialize()\nSet o = New Loop1\nEnd Sub")],
        "Sub Main()\nDim a As Loop1\nSet a = New Loop1\nEnd Sub",
    )
    .unwrap_err();
    assert!(e.contains("28"), "{e}");
}

#[test]
fn arrays_and_records_of_objects() {
    let out = run(
        &[("Person", PERSON)],
        "Type Team\nBoss As Person\nSize As Long\nEnd Type\nSub Main()\nDim p(1 To 2) As Person, t As Team, u As Team\nSet p(1) = New Person\np(1).Name = \"x\"\nSet t.Boss = p(1)\nt.Boss.Age = 9\nu = t\nu.Size = 2\nDebug.Print p(1).Age, u.Boss.Name, t.Size, p(2) Is Nothing\nEnd Sub",
    );
    assert_eq!(out, "9\tX\t0\tTrue");
}
