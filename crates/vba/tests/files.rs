// SPDX-License-Identifier: MIT OR Apache-2.0
//! The statements and functions about files, over a disk that is a map in memory.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;

use celdas_vba::{CallArg, Host, ModuleKind, Obj, Project, SourceModule, Value, VbError, Vm};

#[derive(Default)]
struct Disk {
    files: BTreeMap<String, Vec<u8>>,
    written: Vec<String>,
}

impl Host for Disk {
    fn member(&mut self, _: &Obj, name: &str, _: &[CallArg], _: Option<Value>) -> Result<Value, VbError> {
        Err(VbError::no_member(name))
    }
    fn global(&mut self, _: &str, _: &[CallArg], _: Option<Value>) -> Result<Option<Value>, VbError> {
        Ok(None)
    }
    fn read_file(&mut self, path: &str) -> Result<Vec<u8>, VbError> {
        self.files.get(path).cloned().ok_or_else(|| VbError::new(53, "File not found"))
    }
    fn write_file(&mut self, path: &str, bytes: &[u8], done: bool) -> Result<(), VbError> {
        self.files.insert(path.into(), bytes.into());
        if done {
            self.written.push(path.into());
        }
        Ok(())
    }
}

/// Runs `Main`: what it printed, joined with `|`, or its error, and the disk it left.
fn run(files: &[(&str, &[u8])], declarations: &str, code: &str) -> (String, Disk) {
    let mut disk = Disk { files: files.iter().map(|(n, b)| (n.to_string(), b.to_vec())).collect(), ..Disk::default() };
    let source = format!("{declarations}\nSub Main()\n{code}\nEnd Sub");
    let project = Project::from_sources(vec![SourceModule { name: "M".into(), kind: ModuleKind::Standard, source }]);
    let mut vm = Vm::new(&project, &mut disk);
    let out = match vm.run("Main", Vec::new()) {
        Ok(_) => vm.debug.join("|"),
        Err(e) => format!("error {}: {}", e.number, vm.debug.join("|")),
    };
    drop(vm);
    (out, disk)
}

fn prints(files: &[(&str, &[u8])], code: &str, want: &str) {
    assert_eq!(run(files, "", code).0, want, "{code}");
}

#[test]
fn input_reads_what_write_wrote() {
    let code = "Open \"a\" For Output As #1\n\
        Write #1, \"uno, dos\", 3.5, True, #1/2/2026#, Null, CVErr(2007)\nWrite #1, #1/2/2026 10:30:00#\nClose #1\n\
        Dim s As String, n As Double, b As Boolean, d As Date, v, e, w\n\
        Open \"a\" For Input As #1\nInput #1, s, n, b, d, v, e\nInput #1, w\n\
        Debug.Print s & \"/\" & n & \"/\" & b & \"/\" & Year(d) & \"/\" & IsNull(v) & \"/\" & IsError(e) & \"/\" & Hour(w) & \"/\" & EOF(1)\nClose #1";
    let (out, disk) = run(&[], "", code);
    assert_eq!(out, "uno, dos/3.5/True/2026/True/True/10/True");
    assert_eq!(
        String::from_utf8(disk.files["a"].clone()).unwrap(),
        "\"uno, dos\",3.5,#TRUE#,#2026-01-02#,#NULL#,#ERROR 2007#\r\n#2026-01-02 10:30:00#\r\n"
    );
}

#[test]
fn input_takes_plain_comma_separated_text() {
    let csv: &[u8] = b"  uno dos ,12, x\r\n\"a \"\"b\r\n7 8\r\n,\r\n";
    prints(
        &[("a", b"  uno dos ,12, x\r\n7 8\r\n,fin")],
        "Dim s As String, n As Integer, v, a As Integer, b As Integer, x, y\nOpen \"a\" For Input As #1\n\
         Input #1, s, n, v, a, b, x, y\nDebug.Print \"[\" & s & \"]\" & n & TypeName(v) & a & b & TypeName(x) & y",
        "[uno dos ]12String78Emptyfin",
    );
    prints(&[("a", csv)], "Dim s As String\nOpen \"a\" For Input As #1\nDo Until EOF(1)\nInput #1, s\nLoop\nInput #1, s", "error 62: ");
}

#[test]
fn lines_end_at_a_carriage_return() {
    let code = "Dim s As String\nOpen \"a\" For Input As #1\nDo Until EOF(1)\nLine Input #1, s\nDebug.Print Replace(s, vbLf, \"^\")\nLoop";
    prints(&[("a", b"uno\r\ndos\rtres\ncuatro")], code, "uno|dos|tres^cuatro");
    // A text file ends at its first Ctrl+Z.
    prints(&[("a", b"uno\r\n\x1Ados")], code, "uno");
}

#[test]
fn a_whole_file_is_read_with_its_length() {
    for how in ["Input(LOF(1), #1)", "Input$(LOF(1), 1)"] {
        prints(
            &[("a", "día\r\n2".as_bytes())],
            &format!("Open \"a\" For Input As #1\nDebug.Print Replace({how}, vbCrLf, \"/\") & EOF(1)"),
            "día/2True",
        );
    }
    prints(&[("a", b"d\xEDa")], "Open \"a\" For Input As #1\nDebug.Print Input(1, #1) & \"-\" & Input(2, #1)", "d-ía");
    prints(&[("a", b"abc")], "Open \"a\" For Input As #1\nDebug.Print Input(4, #1)", "error 62: ");
    let get = "Dim s As String\nOpen \"a\" For Binary Access Read As #1\ns = Space$(LOF(1))\nGet #1, , s\nDebug.Print s & Loc(1) & EOF(1)\nGet #1, , s\nDebug.Print EOF(1)";
    prints(&[("a", b"d\xEDa")], get, "día3False|True");
}

#[test]
fn bytes_go_and_come_back() {
    let code = "Dim b() As Byte, i As Integer, l As Long, d As Double, s As String, f As Boolean, c As Currency\n\
        Open \"a\" For Binary As #1\nPut #1, , 258\nPut #1, , 70000\nPut #1, , 1.5\nPut #1, , \"ño\"\nPut #1, , True\nc = 2.5\nPut #1, , c\n\
        Debug.Print LOF(1) & \" \" & Seek(1)\n\
        Seek #1, 1\nGet #1, , i\nGet #1, , l\nGet #1, , d\ns = \"  \"\nGet #1, , s\nGet #1, , f\nc = 0\nGet #1, , c\n\
        Debug.Print i & \" \" & l & \" \" & d & \" \" & s & \" \" & f & \" \" & c\n\
        ReDim b(1)\nGet #1, 1, b\nDebug.Print b(0) & \" \" & b(1)\nPut #1, 2, b(0)\nClose #1";
    let (out, disk) = run(&[], "", code);
    assert_eq!(out, "26 27|258 70000 1.5 ño True 2.5|2 1");
    assert_eq!(disk.files["a"][..6], [2, 2, 0x70, 0x11, 1, 0]);
    assert_eq!(disk.written, ["a"]);
}

#[test]
fn records_have_a_place_of_their_own() {
    let types = "Type P\nName As String * 5\nAge As Integer\nNote As String\nMark(1 To 2) As Byte\nEnd Type";
    let code = "Dim a As P, b As P, i\nOpen \"a\" For Random As #1 Len = 20\n\
        a.Name = \"Ana\": a.Age = 30: a.Note = \"sí\": a.Mark(2) = 9\nPut #1, 3, a\n\
        a.Name = \"Luisa\": a.Age = 41\nPut #1, 1, a\nDebug.Print LOF(1) / 20 & \" \" & Seek(1) & \" \" & Loc(1)\n\
        Get #1, 3, b\nDebug.Print b.Name & b.Age & b.Note & b.Mark(2) & EOF(1)\nGet #1, , b\nDebug.Print EOF(1)\n\
        Dim v, w\nv = \"x\"\nPut #1, 2, v\nGet #1, 2, w\nDebug.Print w\nPut #1, 2, String(40, \"x\")";
    let (out, _) = run(&[], types, code);
    assert_eq!(out, "error 59: 3 2 1|Ana  30sí9False|True|x");
}

#[test]
fn arrays_keep_the_order_of_the_language() {
    let code = "Dim a(1, 1) As Byte, i\na(0, 0) = 1: a(1, 0) = 2: a(0, 1) = 3: a(1, 1) = 4\nOpen \"a\" For Binary As #1\nPut #1, , a\n\
        Dim b(1, 1) As Byte\nGet #1, 1, b\nDebug.Print b(1, 0) & b(0, 1)\nClose #1\n\
        Dim c() As Integer, d() As Integer\nReDim c(2 To 4)\nc(4) = 7\nOpen \"b\" For Random As #1\nPut #1, 1, c\nGet #1, 1, d\nDebug.Print LBound(d) & UBound(d) & d(4)";
    let (out, disk) = run(&[], "", code);
    assert_eq!(out, "23|247");
    assert_eq!(disk.files["a"], [1, 2, 3, 4]);
}

#[test]
fn hostile_files_are_errors() {
    // An array that says it has more elements than the file has bytes.
    let huge = [1u8, 0, 0xFF, 0xFF, 0xFF, 0x7F, 0, 0, 0, 0];
    prints(&[("a", &huge)], "Dim d() As Integer\nOpen \"a\" For Random As #1\nGet #1, 1, d", "error 59: ");
    prints(&[("a", &[0xFF; 8])], "Dim v\nOpen \"a\" For Binary As #1\nGet #1, , v", "error 458: ");
    prints(&[("a", b"")], "Dim n As Long\nOpen \"a\" For Binary As #1\nGet #1, 2000000000, n", "error 63: ");
    prints(&[("a", b"")], "Open \"a\" For Binary As #1\nPut #1, 0, 1", "error 63: ");
}

#[test]
fn a_file_is_used_only_as_it_was_opened() {
    prints(&[], "Open \"no\" For Input As #1", "error 53: ");
    prints(&[], "Print #1, 5", "error 52: ");
    prints(&[("a", b"x")], "Open \"a\" For Input As #1\nPrint #1, 5", "error 54: ");
    prints(&[("a", b"x")], "Open \"a\" For Output As #1\nOpen \"b\" For Output As #1", "error 55: ");
    prints(&[("a", b"x")], "Open \"a\" For Output As #1\nOpen \"a\" For Input As #2", "error 55: ");
    prints(&[("a", b"x")], "Open \"a\" For Input As #1\nOpen \"a\" For Input As #2\nDebug.Print FreeFile & \" \" & FreeFile(1)", "3 256");
    prints(&[("a", b"x")], "Dim n As Byte\nOpen \"a\" For Input As #1\nGet #1, , n", "error 54: ");
    prints(&[("a", b"x")], "Open \"a\" For Binary Access Read As #1\nPut #1, , 1", "error 75: ");
    prints(&[("a", b"x")], "Open \"a\" For Binary Access Write As #1\nDim n As Byte\nGet #1, , n", "error 75: ");
}

#[test]
fn what_a_macro_leaves_open_is_written_when_it_ends_but_not_when_it_fails() {
    let (_, disk) = run(&[("a", b"viejo\r\n")], "", "Open \"a\" For Append As #1\nPrint #1, \"nuevo\"\nLock #1, 1 To 3\nUnlock #1\nEnd");
    assert_eq!(disk.files["a"], b"viejo\r\nnuevo\r\n");
    let (out, disk) = run(&[("a", b"viejo\r\n")], "", "Open \"a\" For Append As #1\nPrint #1, \"nuevo\"\nError 5");
    assert_eq!((out.as_str(), disk.files["a"].as_slice()), ("error 5: ", b"viejo\r\n".as_slice()));
    // Text added to a file that isn't UTF-8 stays as the rest of it.
    let (_, disk) = run(&[("a", b"\xF1\r\n")], "", "Open \"a\" For Append As #1\nPrint #1, \"ñ\"\nReset");
    assert_eq!(disk.files["a"], b"\xF1\r\n\xF1\r\n");
}

#[test]
fn width_breaks_the_lines() {
    let (_, disk) = run(&[], "", "Dim i\nOpen \"a\" For Output As #1\nWidth #1, 5\nFor i = 0 To 9\nPrint #1, Chr(48 + i);\nNext");
    assert_eq!(disk.files["a"], b"01234\r\n56789");
}

#[test]
fn bytes_and_text_turn_into_each_other() {
    let code = "Dim b() As Byte, s As String\nb = StrConv(\"año\", vbFromUnicode)\nDebug.Print UBound(b) & \" \" & b(1)\n\
        Debug.Print StrConv(b, vbUnicode)\nb = \"hé\"\nDebug.Print UBound(b) & \" \" & b(2)\ns = b\nDebug.Print s\n\
        Open \"a\" For Input As #1\nDebug.Print StrConv(InputB(LOF(1), #1), vbUnicode)";
    prints(&[("a", b"\xBFqu\xE9?")], code, "2 241|año|3 233|hé|¿qué?");
}

#[test]
fn words_of_files_are_still_names() {
    let code = "Dim Name, width, r\nName = \"x\"\nwidth = 3\nr = Reset(2)\nDebug.Print Name & width & r";
    assert_eq!(run(&[], "Function Reset(n)\nReset = n * 2\nEnd Function", code).0, "x34");
}
