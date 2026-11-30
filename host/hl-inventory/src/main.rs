//! hl-inventory: the original Half-Life data as tables, and what hl-psx does with
//! each row. See SCHEMA.md. Every table derives from the player's own install and
//! the public SDK sources: write them outside the repository.

#[path = "../../hl-catalogue/src/mdl.rs"]
#[allow(dead_code)]
mod mdl;
#[path = "../../hl-catalogue/src/sdk.rs"]
#[allow(dead_code)]
mod sdk;
mod extract;
mod measure;
mod port;
mod sdkai;
mod tsv;

use std::path::PathBuf;
use std::process::exit;

const HELP: &str = "hl-inventory: original-game inventory and port coverage

  extract <valve dir> <sdk dir> <repo> <out dir>
      raw tables from the install (maps, models, sounds) and the SDK sources
  port <repo> <git ref> <cook tree or -> <out dir> [declared port-tasks.tsv]
      the port's own tables at a ref (contract, roster, cook reports, cooked logic);
      the declared task table's evidence identifiers are checked against the ref
  measure <db> <out dir> <scope>
      greedy payoff of SDK task types and entity classes over a map scope
";

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = match a.first().map(String::as_str) {
        Some("extract") if a.len() == 5 => {
            extract::run(&PathBuf::from(&a[1]), &PathBuf::from(&a[2]), &PathBuf::from(&a[3]), &PathBuf::from(&a[4]))
        }
        Some("port") if a.len() == 5 || a.len() == 6 => {
            let decl = a.get(5).map(PathBuf::from);
            port::run(&PathBuf::from(&a[1]), &a[2], &a[3], &PathBuf::from(&a[4]), decl.as_deref())
        }
        Some("measure") if a.len() == 4 => measure::run(&PathBuf::from(&a[1]), &PathBuf::from(&a[2]), &a[3]),
        _ => {
            eprint!("{HELP}");
            exit(2)
        }
    };
    if let Err(e) = r {
        eprintln!("hl-inventory: {e}");
        exit(1);
    }
}
