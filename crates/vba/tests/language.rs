//! The constructions of the language, one small program each: what it prints is what the
//! language's reference says.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use celdas_vba::{ModuleKind, NoHost, Project, SourceModule, Vm};
#[test]
fn constructions_print_what_the_language_says() {
    let mut wrong = Vec::new();
    let cases: &[(&str, &str, &str)] = &[
        (
            "resume next",
            "Sub Main()\nOn Error GoTo h\nDim i\ni = 1/0\nDebug.Print \"after\"\nExit Sub\nh:\nDebug.Print Err.Number\nResume Next\nEnd Sub",
            "11|after",
        ),
        ("resume", "Sub Main()\nDim d\nOn Error GoTo h\nDebug.Print 1/d\nExit Sub\nh:\nd = 1\nResume\nEnd Sub", "1"),
        ("resume label", "Sub Main()\nOn Error GoTo h\nDim i\ni = 1/0\nfin:\nDebug.Print \"fin\"\nExit Sub\nh:\nResume fin\nEnd Sub", "fin"),
        (
            "resume in loop",
            "Sub Main()\nDim i, n\nOn Error GoTo h\nFor i = 1 To 3\nn = n + 1/(i-2)\nnx:\nNext\nDebug.Print i & \" \" & n\nExit Sub\nh:\nResume Next\nEnd Sub",
            "4 0",
        ),
        (
            "type",
            "Type P\nName As String\nAge As Long\nEnd Type\nSub Main()\nDim a As P, b As P\na.Name = \"x\"\na.Age = 3\nb = a\nb.Age = 4\nDebug.Print a.Name & a.Age & b.Age\nEnd Sub",
            "x34",
        ),
        (
            "type array",
            "Type P\nN As Long\nEnd Type\nSub Main()\nDim a(1 To 2) As P\na(1).N = 5\na(2).N = 6\nDebug.Print a(1).N + a(2).N\nEnd Sub",
            "11",
        ),
        (
            "property",
            "Private mV\nProperty Get V()\nV = mV\nEnd Property\nProperty Let V(x)\nmV = x * 2\nEnd Property\nSub Main()\nV = 4\nDebug.Print V\nEnd Sub",
            "8",
        ),
        ("enum", "Enum E\na = 1\nb\nc = 10\nd\nEnd Enum\nSub Main()\nDebug.Print b + d\nDebug.Print E.c\nEnd Sub", "13|10"),
        ("gosub", "Sub Main()\nGoSub s\nDebug.Print \"b\"\nExit Sub\ns:\nDebug.Print \"a\"\nReturn\nEnd Sub", "a|b"),
        ("on goto", "Sub Main()\nOn 2 GoTo a, b\na:\nDebug.Print 1\nb:\nDebug.Print 2\nEnd Sub", "2"),
        ("date lit", "Sub Main()\nDebug.Print Year(#1/2/2020#)\nEnd Sub", "2020"),
        ("byref elem", "Sub Inc(x)\nx = x + 1\nEnd Sub\nSub Main()\nDim a(1)\na(0) = 1\nInc a(0)\nDebug.Print a(0)\nEnd Sub", "2"),
        ("byref array", "Sub Fill(x())\nx(0) = 7\nEnd Sub\nSub Main()\nDim a(1)\nFill a\nDebug.Print a(0)\nEnd Sub", "7"),
        ("byref paren", "Sub Inc(x)\nx = x + 1\nEnd Sub\nSub Main()\nDim a\na = 1\nInc (a)\nDebug.Print a\nEnd Sub", "1"),
        ("byref named", "Sub Inc(k, x)\nx = x + 1\nEnd Sub\nSub Main()\nDim a\na = 1\nInc x:=a, k:=0\nDebug.Print a\nEnd Sub", "2"),
        (
            "byref obj",
            "Sub Mk(c As Collection)\nSet c = New Collection\nc.Add 1\nEnd Sub\nSub Main()\nDim a As Collection\nMk a\nDebug.Print a.Count\nEnd Sub",
            "1",
        ),
        ("mid stmt", "Sub Main()\nDim s\ns = \"abcd\"\nMid(s, 2, 2) = \"XY\"\nDebug.Print s\nEnd Sub", "aXYd"),
        ("lset", "Sub Main()\nDim s As String\ns = \"     \"\nLSet s = \"ab\"\nDebug.Print s & \"/\"\nEnd Sub", "ab   /"),
        ("fixed str", "Sub Main()\nDim s As String * 3\ns = \"abcdef\"\nDebug.Print s\nEnd Sub", "abc"),
        ("suffix", "Sub Main()\nDim a$, b%, c&, d#\na$ = \"q\"\nb% = 3\nDebug.Print a$ & b% & 5&\nEnd Sub", "q35"),
        ("hex", "Sub Main()\nDebug.Print &HFF + &O10\nEnd Sub", "263"),
        ("opt base", "Option Base 1\nSub Main()\nDim a(3)\nDebug.Print LBound(a)\nDebug.Print LBound(Array(1,2))\nEnd Sub", "1|1"),
        ("compare text", "Option Compare Text\nSub Main()\nDebug.Print \"A\" = \"a\"\nEnd Sub", "True"),
        ("for each array", "Sub Main()\nDim v\nFor Each v In Array(1,2)\nDebug.Print v\nNext v\nEnd Sub", "1|2"),
        ("nested array", "Sub Main()\nDim v\nv = Array(Array(1,2),3)\nDebug.Print v(0)(1)\nEnd Sub", "2"),
        ("lines num", "Sub Main()\n10 Debug.Print 1\n20 GoTo 40\n30 Debug.Print 2\n40 Debug.Print Erl\nEnd Sub", "1|0"),
        ("single if else", "Sub Main()\nIf 1 = 2 Then Debug.Print 1 Else Debug.Print 2: Debug.Print 3\nEnd Sub", "2|3"),
        ("cond comp", "#If VBA7 Then\nSub Main()\nDebug.Print 7\nEnd Sub\n#Else\nSub Main()\nEnd Sub\n#End If", "7"),
        ("callbyname", "Sub Main()\nDim c As New Collection\nCallByName c, \"Add\", 1, 5\nDebug.Print CallByName(c, \"Count\", 2)\nEnd Sub", "1"),
        (
            "err raise src",
            "Sub Main()\nOn Error Resume Next\nErr.Raise vbObjectError + 5, \"Me\", \"Bad\"\nDebug.Print Err.Source & Err.Description & (Err.Number - vbObjectError)\nEnd Sub",
            "MeBad5",
        ),
        ("as new", "Sub Main()\nDim c As New Collection\nc.Add 1\nSet c = Nothing\nDebug.Print c.Count\nEnd Sub", "0"),
        ("bang", "Sub Main()\nDim c As New Collection\nc.Add 9, \"k\"\nDebug.Print c!k\nEnd Sub", "9"),
        (
            "with nested",
            "Sub Main()\nDim c As New Collection\nWith c\n.Add 1\nWith New Collection\n.Add 2\n.Add 3\nDebug.Print .Count\nEnd With\nDebug.Print .Count\nEnd With\nEnd Sub",
            "2|1",
        ),
        (
            "filter etc",
            "Sub Main()\nDebug.Print Join(Filter(Array(\"ab\",\"cd\",\"ae\"),\"a\"),\",\")\nDebug.Print Choose(2,\"x\",\"y\") & Switch(False,1,True,2) & IIf(1,3,4) & StrReverse(\"ab\") & Partition(5,0,20,5)\nEnd Sub",
            "ab,ae|y23ba 5: 9",
        ),
        (
            "dates",
            "Sub Main()\nDebug.Print Format(DateAdd(\"m\",1,DateSerial(2020,1,31)),\"yyyy-mm-dd\") & DateDiff(\"d\",#1/1/2020#,#2/1/2020#) & DatePart(\"q\",#5/1/2020#) & MonthName(2,True) & WeekdayName(1)\nEnd Sub",
            "2020-02-29312FebSunday",
        ),
        ("money", "Sub Main()\nDim c As Currency\nc = 1.23456\nDebug.Print c\nDebug.Print CDec(\"1.5\") + 1\nEnd Sub", "1.2346|2.5"),
        (
            "typename",
            "Sub Main()\nDim a() As Long, v\nDebug.Print TypeName(a) & TypeName(v) & TypeName(1.5) & TypeName(\"\") & VarType(a)\nEnd Sub",
            "Long()EmptyDoubleString8195",
        ),
        ("financial", "Sub Main()\nDebug.Print Round(Pmt(0.01,12,-1000),2) & \" \" & Round(FV(0.01,12,-100),2)\nEnd Sub", "88.85 1268.25"),
        ("overflow", "Sub Main()\nOn Error Resume Next\nDim i As Integer\ni = 40000\nDebug.Print Err.Number\nEnd Sub", "6"),
        ("int ovf", "Sub Main()\nOn Error Resume Next\nDim x\nx = 200 * 200\nDebug.Print Err.Number\nEnd Sub", "6"),
        ("redim preserve 2d", "Sub Main()\nDim a()\nReDim a(1,1)\na(1,1)=4\nReDim Preserve a(1,2)\nDebug.Print a(1,1) & UBound(a,2)\nEnd Sub", "42"),
        (
            "on error -1",
            "Sub Main()\nOn Error GoTo h\nDim x\nx=1/0\nExit Sub\nh:\nOn Error GoTo -1\nOn Error GoTo k\nx=1/0\nExit Sub\nk:\nDebug.Print \"k\"\nEnd Sub",
            "k",
        ),
        ("do until", "Sub Main()\nDim i\nDo Until i = 3: i = i + 1: Loop\nDebug.Print i\nEnd Sub", "3"),
        ("static fn", "Function N()\nStatic c\nc = c + 1\nN = c\nEnd Function\nSub Main()\nN\nCall N\nDebug.Print N()\nEnd Sub", "3"),
        ("line cont", "Sub Main()\nDebug.Print 1 + _\n 2 ' c\nRem hi\nEnd Sub", "3"),
        ("const expr", "Const A = 2, B As Long = A * 3\nSub Main()\nDebug.Print B\nEnd Sub", "6"),
        ("ubound err", "Sub Main()\nDim a() As Long\nOn Error Resume Next\nDebug.Print UBound(a)\nDebug.Print Err.Number\nEnd Sub", "9"),
        ("like", "Sub Main()\nDebug.Print \"a1b\" Like \"a#[a-c]\"\nEnd Sub", "True"),
        ("string$", "Sub Main()\nDebug.Print String$(3,\"x\") & Left$(\"abc\",1) & Chr$(65) & Space$(1) & \".\"\nEnd Sub", "xxxaA ."),
        (
            "paramarray",
            "Function S(ParamArray p())\nDim v\nFor Each v In p\nS = S + v\nNext\nEnd Function\nSub Main()\nDebug.Print S(1,2,3)\nEnd Sub",
            "6",
        ),
        ("ismissing", "Function M(Optional x)\nM = IsMissing(x)\nEnd Function\nSub Main()\nDebug.Print M() & M(1)\nEnd Sub", "TrueFalse"),
        // Declarations.
        ("block label", "Sub Main()\nDim i\ntop:\ni = i + 1\nIf i < 3 Then GoTo top\nDebug.Print i\nEnd Sub", "3"),
        ("line numbers", "Sub Main()\nOn Error GoTo h\n10 Dim a\n20 a = 1 / 0\nExit Sub\nh: Debug.Print Erl\nEnd Sub", "20"),
        (
            "nested types",
            "Type A\nX As Long\nY(1 To 2) As Integer\nEnd Type\nType B\nP As A\nQ() As A\nEnd Type\nSub Main()\nDim v As B, w As B\nv.P.Y(2) = 7\nReDim v.Q(1 To 2)\nv.Q(2).X = 5\nw = v\nw.Q(2).X = 6\nw.P.Y(2) = 8\nDebug.Print v.P.Y(2) & v.Q(2).X & w.P.Y(2) & w.Q(2).X\nReDim Preserve v.Q(1 To 3)\nDebug.Print v.Q(2).X & v.Q(3).X\nEnd Sub",
            "7586|50",
        ),
        (
            "with record",
            "Type A\nX As Long\nEnd Type\nSub Main()\nDim v(1 To 2) As A\nWith v(2)\n.X = 4\n.X = .X + 1\nEnd With\nDebug.Print v(1).X & v(2).X\nEnd Sub",
            "05",
        ),
        (
            "record byref",
            "Type A\nX As Long\nEnd Type\nSub Inc(r As A)\nr.X = r.X + 1\nEnd Sub\nFunction Mk(n) As A\nMk.X = n\nEnd Function\nSub Main()\nDim v As A\nv = Mk(4)\nInc v\nDebug.Print v.X & Mk(8).X\nEnd Sub",
            "58",
        ),
        (
            "array byref",
            "Sub Fill(a() As Long)\nReDim a(1 To 3)\na(2) = 9\nEnd Sub\nSub Main()\nDim a() As Long\nFill a\nDebug.Print a(2) & UBound(a)\nEnd Sub",
            "93",
        ),
        ("array copies", "Sub Main()\nDim a(2) As Long, v\nv = a\nv(1) = 5\nDebug.Print a(1) & v(1)\nEnd Sub", "05"),
        (
            "array result",
            "Function F() As Long()\nDim r(1 To 2) As Long\nr(2) = 3\nF = r\nEnd Function\nSub Main()\nDim x() As Long\nx = F()\nDebug.Print x(2) & F()(2)\nEnd Sub",
            "33",
        ),
        ("fixed redim", "Sub Main()\nDim a(2)\nOn Error Resume Next\nReDim a(5)\nDebug.Print Err.Number\nEnd Sub", "10"),
        (
            "erase",
            "Sub Main()\nDim a(1 To 2) As Long, b()\na(1) = 4\nReDim b(3)\nErase a, b\nOn Error Resume Next\nDebug.Print a(1)\nDebug.Print UBound(b)\nDebug.Print Err.Number\nEnd Sub",
            "0|9",
        ),
        (
            "static in fn",
            "Function N(Optional r As Boolean) As Long\nStatic c As Long\nIf r Then c = 0\nc = c + 1\nN = c\nEnd Function\nSub Main()\nDebug.Print N() & N() & N(True) & N()\nEnd Sub",
            "1212",
        ),
        // Errors.
        (
            "err raise",
            "Sub A()\nErr.Raise vbObjectError + 5, \"Mine\", \"Oh\"\nEnd Sub\nSub Main()\nOn Error Resume Next\nA\nDebug.Print Err.Number - vbObjectError & Err.Source & Err.Description\nErr.Clear\nDebug.Print Err.Number & Err.Description\nEnd Sub",
            "5MineOh|0",
        ),
        (
            "error in callee",
            "Sub A()\nDim x\nx = 1 / 0\nDebug.Print \"no\"\nEnd Sub\nSub Main()\nOn Error Resume Next\nA\nDebug.Print \"yes\" & Err.Number\nEnd Sub",
            "yes11",
        ),
        (
            "resume in loop",
            "Sub Main()\nDim i, s\nOn Error GoTo h\nFor i = 1 To 3\ns = s & 6 / (i - 2)\nskip:\nNext\nDebug.Print s\nExit Sub\nh:\ns = s & \"e\"\nResume skip\nEnd Sub",
            "-6e6",
        ),
        (
            "handler twice",
            "Sub Main()\nDim n\nOn Error GoTo h\nn = 1 / 0\nn = CLng(\"q\")\nDebug.Print \"done\"\nExit Sub\nh:\nDebug.Print Err.Number\nResume Next\nEnd Sub",
            "11|13|done",
        ),
        (
            "error in handler",
            "Sub A()\nOn Error GoTo h\nDim x\nx = 1 / 0\nExit Sub\nh:\nx = CLng(\"q\")\nEnd Sub\nSub Main()\nOn Error Resume Next\nA\nDebug.Print Err.Number\nEnd Sub",
            "13",
        ),
        (
            "if resume next",
            "Sub Main()\nOn Error Resume Next\nIf 1 / 0 = 1 Then\nDebug.Print \"in\"\nEnd If\nDebug.Print Err.Number\nEnd Sub",
            "in|11",
        ),
        // Numbers and text.
        ("variant widens", "Sub Main()\nDim v\nv = 32767\nv = v + 1\nDebug.Print TypeName(v) & v\nEnd Sub", "Long32768"),
        (
            "long overflow",
            "Sub Main()\nDim a As Long\na = 2147483647\nOn Error Resume Next\na = a + 1\nDebug.Print Err.Number & a\nEnd Sub",
            "62147483647",
        ),
        ("int division", "Sub Main()\nDebug.Print -7 \\ 2, -7 Mod 3, 7.6 \\ 2, 5.5 Mod 3\nEnd Sub", "-3\t-1\t4\t0"),
        ("bankers", "Sub Main()\nDebug.Print CInt(0.5) & CInt(1.5) & CLng(2.5) & Round(0.125, 2)\nEnd Sub", "0220.12"),
        (
            "currency",
            "Sub Main()\nDim c As Currency\nc = 0.1\nDebug.Print c * 3 = 0.3, TypeName(c * 2), CCur(\"12.34567\")\nEnd Sub",
            "True\tCurrency\t12.3457",
        ),
        (
            "date sums",
            "Sub Main()\nDim d As Date\nd = #1/31/2024#\nDebug.Print TypeName(d + 1), TypeName(d - d), Format(d + 1, \"yyyy-mm-dd\")\nEnd Sub",
            "Date\tDouble\t2024-02-01",
        ),
        (
            "logic",
            "Sub Main()\nDebug.Print 5 And 3, 5 Or 3, 5 Xor 3, Not 5, 5 Imp 3, 5 Eqv 3\nDebug.Print True And 6, Null Or True\nEnd Sub",
            "1\t7\t6\t-6\t-5\t-7|6\tTrue",
        ),
        ("string + ", "Sub Main()\nDebug.Print \"1\" + 2, \"1\" + \"2\", \"1\" & 2, 1 & Null & 2\nEnd Sub", "3\t12\t12\t12"),
        ("concat order", "Sub Main()\nDebug.Print 1 + 2 & 3 + 4, -2 ^ 2, 2 ^ -1, 2 ^ 3 ^ 2\nEnd Sub", "37\t-4\t0.5\t64"),
        ("mid statement", "Sub Main()\nDim s\ns = \"abcdef\"\nMid(s, 2, 2) = \"XYZ\"\nMid$(s, 6) = \"!!\"\nDebug.Print s\nEnd Sub", "aXYde!"),
        (
            "named args",
            "Function F(a, Optional b = 2, Optional c = 3)\nF = a & b & c\nEnd Function\nSub Main()\nDebug.Print F(1, c:=9), F(c:=7, a:=5), F(1, , 4)\nDebug.Print Replace(Expression:=\"aa\", Find:=\"a\", Replace:=\"b\", Count:=1)\nEnd Sub",
            "129\t527\t124|ba",
        ),
        (
            "compare text",
            "Option Compare Text\nSub Main()\nDebug.Print \"A\" = \"a\", InStr(\"xA\", \"a\"), \"Ab\" Like \"aB\", StrComp(\"A\", \"a\", vbBinaryCompare)\nSelect Case \"HI\"\nCase \"hi\"\nDebug.Print \"same\"\nEnd Select\nEnd Sub",
            "True\t2\tTrue\t-1|same",
        ),
        (
            "call by value",
            "Sub Two(a, b)\na = 5\nb = 6\nEnd Sub\nSub Main()\nDim x, y\nx = 1: y = 2\nTwo (x), y\nDebug.Print x & y\nCall Two(x, (y))\nDebug.Print x & y\nEnd Sub",
            "16|56",
        ),
        (
            "weeks",
            "Sub Main()\nDebug.Print DatePart(\"ww\", #1/1/2024#), DatePart(\"ww\", #12/31/2024#, vbMonday, vbFirstFourDays), DatePart(\"ww\", #1/1/2023#, vbMonday, vbFirstFourDays), DatePart(\"y\", #3/1/2024#)\nDebug.Print DateDiff(\"yyyy\", #12/31/2023#, #1/1/2024#), DateDiff(\"h\", #10:59:00 AM#, #11:01:00 AM#), DateDiff(\"ww\", #1/6/2024#, #1/7/2024#)\nEnd Sub",
            "1\t1\t52\t61|1\t1\t1",
        ),
        (
            "depreciation",
            "Sub Main()\nDebug.Print Round(DDB(1000, 100, 5, 2), 2) & \" \" & SLN(1000, 100, 5) & \" \" & SYD(1000, 100, 5, 1)\nEnd Sub",
            "240 180 300",
        ),
        (
            "rates",
            "Sub Main()\nDim v(2) As Double\nv(0) = -100: v(1) = 60: v(2) = 60\nDebug.Print Round(IRR(v), 4), Round(NPV(0.1, v), 4), Round(Rate(12, -88.85, 1000), 4), Round(NPer(0.01, -100, 1000), 3), Round(MIRR(v, 0.1, 0.12), 4)\nDebug.Print Round(IPmt(0.01, 2, 12, 1000), 4), Round(PPmt(0.01, 2, 12, 1000), 4), Round(PV(0.01, 12, -100), 2)\nEnd Sub",
            "0.1307\t3.7566\t0.01\t10.589\t0.1278|-9.2115\t-79.6373\t1125.51",
        ),
        (
            "dollar functions",
            "Sub Main()\nDebug.Print FormatCurrency(-1234.5), FormatPercent(0.25), FormatNumber(1234.567, 1), Error(11)\nEnd Sub",
            "($1,234.50)\t25.00%\t1,234.6\tDivision by zero",
        ),
        (
            "for each array",
            "Sub Main()\nDim a(1 To 2, 1 To 2), v, s\na(1, 1) = 1: a(2, 1) = 2: a(1, 2) = 3: a(2, 2) = 4\nFor Each v In a\ns = s & v\nNext\nDebug.Print s\nEnd Sub",
            "1234",
        ),
        (
            "for counter",
            "Sub Main()\nDim i As Integer, d As Double, n\nFor d = 0 To 1 Step 0.25\nn = n + 1\nNext\nFor i = 3 To 1\nn = 99\nNext\nDebug.Print n & i\nEnd Sub",
            "53",
        ),
        (
            "do variants",
            "Sub Main()\nDim i\nDo\ni = i + 1\nLoop While i < 3\nDo\ni = i + 1\nIf i = 6 Then Exit Do\nLoop\nWhile i < 8\ni = i + 1\nWend\nDebug.Print i\nEnd Sub",
            "8",
        ),
        (
            "one line if",
            "Sub Main()\nDim a\nIf True Then a = 1: a = a + 1 Else a = 9: a = 10\nIf a = 2 Then If a = 3 Then Debug.Print \"x\" Else Debug.Print \"y\"\nEnd Sub",
            "y",
        ),
        ("bang", "Sub Main()\nDim c As New Collection\nc.Add 5, \"k\"\nDebug.Print c!k\nEnd Sub", "5"),
        (
            "property in module",
            "Private x\nProperty Get P()\nP = x\nEnd Property\nProperty Let P(v)\nx = v * 2\nEnd Property\nSub Main()\nP = 4\nDebug.Print P\nEnd Sub",
            "8",
        ),
        ("type suffix call", "Sub Main()\nDebug.Print Mid$(\"hello\", 2, 3) & Hex$(-1) & Hex(-1&)\nEnd Sub", "ellFFFFFFFFFFFF"),
    ];
    let names = celdas_vba::ide::Catalog::vba();
    for (n, src, want) in cases {
        // The editor has nothing to say against a program that runs, whatever it declares.
        for d in celdas_vba::ide::analyze("M", &format!("Option Explicit\n{src}"), &names, &[]).diagnostics {
            if d.severity == celdas_vba::ide::Severity::Error || d.message.contains("not defined") {
                wrong.push(format!("{n}: the editor marks {}: {}", d.line, d.message));
            }
        }
        let p = Project::from_sources(vec![SourceModule { name: "M".into(), kind: ModuleKind::Standard, source: src.to_string() }]);
        let mut h = NoHost;
        let mut vm = Vm::new(&p, &mut h);
        vm.set_max_steps(200000);
        let r = vm.run("Main", vec![]);
        let got = vm.debug.join("|");
        if r.is_err() || got != *want {
            wrong.push(format!("{n}: got {got:?}, not {want:?} {:?}", r.err().map(|e| e.to_string())));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
