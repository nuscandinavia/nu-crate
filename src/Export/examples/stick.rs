#[path = "../tests/stick/mod.rs"]
mod stick;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let plan = serde_json::from_slice(&std::fs::read(&args[0]).unwrap()).unwrap();
    stick::build(&plan, std::path::Path::new(&args[1]));
}
