// SPDX-License-Identifier: MIT OR Apache-2.0
//! `Scripting.FileSystemObject` from VBA, in a folder of its own.

use serde_json::json;

use crate::Session;

/// Runs `body` with `d` holding a fresh folder's path; what it printed, and the folder.
fn macro_in_folder(tag: &str, body: &str) -> (Result<Vec<String>, String>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("celdas-fso-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::new();
    s.new_workbook();
    let code = format!(
        "Sub M()\nDim fso As Object, d As String, t As Object, x As Object\nSet fso = CreateObject(\"Scripting.FileSystemObject\")\nd = \"{}\"\n{body}\nEnd Sub\n",
        dir.to_string_lossy()
    );
    s.execute("vba.create", json!({"code": code})).unwrap();
    let r = s.execute("vba.run", json!({"procedure": "M"})).map_err(|e| e.to_string());
    (r.map(|r| r["output"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).collect()), dir)
}

#[test]
fn text_streams_write_read_and_append() {
    let (out, dir) = macro_in_folder(
        "text",
        "Set t = fso.CreateTextFile(fso.BuildPath(d, \"a.txt\"), True)\n\
         t.WriteLine \"uno\"\nt.Write \"dos\"\nt.WriteBlankLines 1\nt.Close\n\
         Set t = fso.OpenTextFile(d & \"/a.txt\", 8)\nt.WriteLine \"tres ñ\"\nt.Close\n\
         Set t = fso.OpenTextFile(d & \"/a.txt\")\n\
         Do Until t.AtEndOfStream\nDebug.Print t.Line & \":\" & t.ReadLine\nLoop\nt.Close\n\
         Set t = fso.GetFile(d & \"/a.txt\").OpenAsTextStream(1)\n\
         Debug.Print t.Read(2) & \"|\" & t.Column\nt.SkipLine\nDebug.Print Replace(t.ReadAll, vbCrLf, \"/\")\n\
         On Error Resume Next\nt.ReadLine\nDebug.Print Err.Number\nErr.Clear\n\
         t.Write \"x\"\nDebug.Print Err.Number\nErr.Clear\nt.Close\n\
         Set t = fso.OpenTextFile(d & \"/no.txt\")\nDebug.Print Err.Number\nErr.Clear\n\
         Set t = fso.CreateTextFile(d & \"/a.txt\", False)\nDebug.Print Err.Number\nErr.Clear\n\
         Set t = fso.CreateTextFile(d & \"/no/a.txt\")\nDebug.Print Err.Number\nErr.Clear\n\
         Set t = fso.CreateTextFile(d & \"/w.txt\", True, True)\nt.Write \"ñ€\"\nt.Close\n\
         Debug.Print fso.OpenTextFile(d & \"/w.txt\").ReadAll\n\
         Set t = fso.CreateTextFile(d & \"/sin cerrar.txt\")\nt.Write \"queda\"",
    );
    assert_eq!(out.unwrap(), ["1:uno", "2:dos", "3:tres ñ", "un|3", "dos/tres ñ/", "62", "54", "53", "58", "76", "ñ€"]);
    assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "uno\r\ndos\r\ntres ñ\r\n");
    assert_eq!(std::fs::read(dir.join("w.txt")).unwrap(), [0xFF, 0xFE, 0xF1, 0, 0xAC, 0x20]);
    assert_eq!(std::fs::read_to_string(dir.join("sin cerrar.txt")).unwrap(), "queda");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_macro_that_fails_leaves_no_half_written_file() {
    let (out, dir) = macro_in_folder("half", "Set t = fso.CreateTextFile(d & \"/a.txt\")\nt.Write \"mitad\"\nErr.Raise 1000");
    assert!(out.is_err());
    assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn folders_and_files_are_listed_copied_moved_and_deleted() {
    let (out, dir) = macro_in_folder(
        "tree",
        "fso.CreateFolder d & \"/in\"\nfso.CreateFolder d & \"/in/sub\"\n\
         For Each n In Array(\"b.csv\", \"a.csv\", \"c.txt\")\nSet t = fso.CreateTextFile(d & \"/in/\" & n)\nt.Write \"123\"\nt.Close\nNext\n\
         For Each x In fso.GetFolder(d & \"/in\").Files\nDebug.Print x.Name & \" \" & x.Size & \" \" & x.Type & \" \" & (Now - x.DateLastModified < 1)\nNext\n\
         Debug.Print fso.GetFolder(d & \"/in\").SubFolders.Count & \" \" & fso.GetFolder(d & \"/in\").Size & \" \" & TypeName(fso.GetFolder(d))\n\
         fso.CreateFolder d & \"/csv\"\nfso.CopyFile d & \"/in/*.csv\", d & \"/csv/\"\n\
         Debug.Print fso.GetFolder(d & \"/csv\").Files.Count\n\
         fso.CopyFolder d & \"/in\", d & \"/copia\"\nDebug.Print fso.FolderExists(d & \"/copia/sub\") & fso.FileExists(d & \"/copia/c.txt\")\n\
         fso.MoveFile d & \"/copia/c.txt\", d & \"/copia/d.txt\"\nDebug.Print fso.FileExists(d & \"/copia/c.txt\") & fso.FileExists(d & \"/copia/d.txt\")\n\
         Set x = fso.GetFile(d & \"/copia/d.txt\")\nx.Name = \"e.txt\"\nDebug.Print fso.FileExists(d & \"/copia/e.txt\")\n\
         On Error Resume Next\nfso.CopyFile d & \"/in/a.csv\", d & \"/csv/a.csv\", False\nDebug.Print Err.Number\nErr.Clear\n\
         fso.MoveFile d & \"/in/a.csv\", d & \"/csv/a.csv\"\nDebug.Print Err.Number\nErr.Clear\n\
         fso.CopyFolder d & \"/in\", d & \"/in/otra\"\nDebug.Print Err.Number\nErr.Clear\n\
         fso.CopyFile d & \"/in/a.csv\", d & \"/in/a.csv\"\nDebug.Print Err.Number\nErr.Clear\n\
         fso.DeleteFile d & \"/in/*.zip\"\nDebug.Print Err.Number\nErr.Clear\nOn Error GoTo 0\n\
         fso.DeleteFile d & \"/in/*.csv\"\nfso.DeleteFolder d & \"/copia\"\n\
         Debug.Print fso.GetFolder(d & \"/in\").Files.Count & fso.FolderExists(d & \"/copia\")",
    );
    assert_eq!(
        out.unwrap(),
        [
            "a.csv 3 CSV File True",
            "b.csv 3 CSV File True",
            "c.txt 3 TXT File True",
            "1 9 Folder",
            "2",
            "TrueTrue",
            "FalseTrue",
            "True",
            "58",
            "58",
            "70",
            "70",
            "53",
            "1False",
        ]
    );
    assert_eq!(std::fs::read_to_string(dir.join("csv/a.csv")).unwrap(), "123");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn paths_are_taken_apart_as_on_windows() {
    let (out, dir) = macro_in_folder(
        "path",
        "Debug.Print fso.GetFileName(\"C:\\datos\\enero.2026.xlsx\") & \" \" & fso.GetBaseName(\"C:\\datos\\enero.2026.xlsx\") & \" \" & fso.GetExtensionName(\"a/b.csv\")\n\
         Debug.Print fso.GetParentFolderName(\"C:\\datos\\x.csv\") & \" \" & fso.GetDriveName(\"C:\\datos\")\n\
         Debug.Print fso.GetAbsolutePathName(d & \"/a/../b\") = d & \"/b\"\n\
         Debug.Print fso.GetTempName Like \"rad?????.tmp\", fso.GetTempName = fso.GetTempName\n\
         Debug.Print fso.FolderExists(fso.GetSpecialFolder(2))",
    );
    assert_eq!(out.unwrap(), ["enero.2026.xlsx enero.2026 csv", "C:\\datos C:", "True", "True\tFalse", "True"]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_macro_never_deletes_the_root_or_the_home_folder() {
    let home = std::env::var("HOME").unwrap_or_default();
    // Asked of the check itself: nothing here goes near a real delete.
    assert!(super::fso::is_vital("/"));
    if !home.is_empty() {
        assert!(super::fso::is_vital(&home));
        assert!(super::fso::is_vital(&format!("{home}/.")));
    }
    assert!(!super::fso::is_vital(&std::env::temp_dir().join("celdas-nada").to_string_lossy()));
}

#[cfg(unix)]
#[test]
fn deleting_a_folder_leaves_what_a_link_points_to() {
    let (out, dir) = macro_in_folder(
        "link",
        "fso.CreateFolder d & \"/fuera\"\nfso.CreateTextFile(d & \"/fuera/a.txt\").Write \"x\"\nfso.CreateFolder d & \"/in\"",
    );
    out.unwrap();
    std::os::unix::fs::symlink(dir.join("fuera"), dir.join("in/enlace")).unwrap();
    super::fso::delete_folder(&dir.join("in").to_string_lossy()).unwrap();
    assert!(dir.join("fuera/a.txt").exists() && !dir.join("in").exists());
    let _ = std::fs::remove_dir_all(dir);
}
