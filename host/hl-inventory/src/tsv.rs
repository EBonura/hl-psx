//! Tab-separated output with a header row, the format `sqlite3 .import` reads.
//! Tabs, newlines and double quotes inside a value become spaces and single
//! quotes (sqlite's tab import treats `"` as a quote character).

use std::fs;
use std::io::Write;
use std::path::Path;

pub struct Table {
    name: String,
    cols: usize,
    buf: String,
    pub rows: usize,
}

pub fn clean(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\t' | '\n' | '\r' => ' ',
            '"' => '\'',
            c => c,
        })
        .collect()
}

impl Table {
    pub fn new(name: &str, header: &[&str]) -> Table {
        let mut buf = header.join("\t");
        buf.push('\n');
        Table {
            name: name.to_string(),
            cols: header.len(),
            buf,
            rows: 0,
        }
    }

    pub fn row<S: AsRef<str>>(&mut self, vals: &[S]) {
        assert_eq!(vals.len(), self.cols, "table {}: row width", self.name);
        for (i, v) in vals.iter().enumerate() {
            if i > 0 {
                self.buf.push('\t');
            }
            self.buf.push_str(&clean(v.as_ref()));
        }
        self.buf.push('\n');
        self.rows += 1;
    }

    pub fn write(&self, dir: &Path) -> Result<(), String> {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let p = dir.join(format!("{}.tsv", self.name));
        let mut f = fs::File::create(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        f.write_all(self.buf.as_bytes())
            .map_err(|e| format!("{}: {e}", p.display()))
    }
}

/// `row![t; a, b, c]` with any Display values.
#[macro_export]
macro_rules! row {
    ($t:expr; $($v:expr),* $(,)?) => {
        $t.row(&[$(format!("{}", $v)),*])
    };
}
