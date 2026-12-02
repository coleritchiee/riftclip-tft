//! Print the stage-1 hold plan for some components, from a saved dataset:
//! `cargo run -p tft --example tft_plan -- [--json] dataset.json DA_Component_TearOfTheGoddess ...`
fn main() {
    let mut args = std::env::args().skip(1).peekable();
    let json = args.peek().is_some_and(|a| a == "--json");
    if json {
        args.next();
    }
    let file = args.next().expect("dataset.json");
    let data: tft::Dataset = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let inv = tft::Inventory { components: args.collect(), ..Default::default() };
    let plan = tft::plan::hold_plan(&data, &inv);
    if json {
        println!("{}", serde_json::to_string(&plan).unwrap());
        return;
    }
    let name = |id: u64| data.comps.iter().find(|c| c.id == id).map_or(String::new(), |c| c.name.clone());
    println!("lines: {:?}", plan.lines.iter().take(5).map(|l| name(*l)).collect::<Vec<_>>());
    for u in plan.units.iter().take(8) {
        println!("{:>14} {:5.2}  {}", u.unit, u.score, u.reasons.join("; "));
    }
    for c in &plan.if_component {
        println!("+{}: up {:?} out {:?} -> {}", c.component, c.up, c.out, c.top_line.map(name).unwrap_or_default());
    }
}
