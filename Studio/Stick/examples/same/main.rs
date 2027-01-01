mod cases;
mod luck;
mod plain;
mod shop;
mod side;

use std::{path::PathBuf, process::ExitCode};

const USE: &str = "same OLD NEW ROOM [CASE …] [--order FILE …] [--luck FROM TO] [--show] [--times]
same --folders ONE TWO
OLD, NEW  the two programs, NEW may be - to look at one program only
ROOM      an empty folder on this disk for the test songs and both results
CASE      only these built-in cases, without a name all of them but the big ones (many, long)
--order   orders of a fresh export or an update (JSON), ROOM in them stands for the folder of each side
--luck    random orders and random damage, one round for each number from FROM to TO
--show    print what is on the stick after each step
--times   print seconds and memory of each step
--folders compare two finished sticks, the databases by their rows";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut told = |word: &str| args.iter().position(|arg| arg == word).map(|at| args.remove(at)).is_some();
    let (show, times) = (told("--show"), told("--times"));
    if let [word, one, two] = &args[..] {
        if word == "--folders" {
            if let Some(bad) = [one, two].into_iter().find(|root| !PathBuf::from(root).join("PIONEER").is_dir()) {
                eprintln!("There is no exported stick in {bad}");
                return ExitCode::from(2);
            }
            let found = shop::apart(&[one, two].map(|root| side::Side { tool: PathBuf::new(), root: PathBuf::from(root) }), "");
            found.iter().for_each(|text| println!("{}", text.chars().take(1200).collect::<String>()));
            return if found.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
        }
    }
    if args.len() < 3 {
        eprintln!("{USE}");
        return ExitCode::from(2);
    }
    let orders = args.iter().position(|arg| arg == "--order").map(|at| args.split_off(at).split_off(1)).unwrap_or_default();
    let mut names = args.split_off(3);
    let rounds = names.iter().position(|arg| arg == "--luck").map(|at| names.split_off(at).split_off(1).iter().map(|text| text.parse().expect("a number")).collect::<Vec<u64>>());
    let tools = [PathBuf::from(&args[0]), PathBuf::from(&args[1])];
    let room = PathBuf::from(&args[2]);
    if let Some(bad) = names.iter().find(|name| !cases::ALL.iter().any(|(known, _)| known == name)) {
        eprintln!("There is no case {bad}");
        return ExitCode::from(2);
    }
    let (mut wrong, mut count) = (0, 0);
    if let Some(ends) = rounds {
        for seed in ends[0]..=ends[ends.len() - 1] {
            let mut shop = shop::Shop::new(&room.join("luck"), &tools, show, times);
            luck::play(&mut shop, &mut luck::Luck::new(seed));
            let found = shop.close(&format!("luck {seed}"));
            wrong += found;
            count += 1;
            if found == 0 || seed < ends[ends.len() - 1] {
                std::fs::remove_dir_all(room.join("luck")).unwrap();
            }
        }
    } else if orders.is_empty() {
        for (name, case) in cases::ALL {
            if !names.iter().any(|own| own == name) && (!names.is_empty() || cases::BIG.contains(name)) {
                continue;
            }
            let mut shop = shop::Shop::new(&room.join(name), &tools, show, times);
            case(&mut shop);
            wrong += shop.close(name);
            count += 1;
        }
    } else {
        let mut shop = shop::Shop::new(&room.join("orders"), &tools, show, times);
        for file in &orders {
            shop.send(&PathBuf::from(file));
        }
        wrong += shop.close("orders");
        count = orders.len();
    }
    if count == 0 {
        eprintln!("Nothing was compared");
        ExitCode::from(2)
    } else if wrong == 0 {
        println!("Both programs did the same, {count} compared");
        ExitCode::SUCCESS
    } else {
        println!("{wrong} differences");
        ExitCode::FAILURE
    }
}
