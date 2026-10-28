// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
use tract_onnx::prelude::*;
fn main() {
    let p = std::env::args().nth(1).unwrap();
    let m = tract_onnx::onnx().with_ignore_value_info(true).model_for_path(&p).unwrap();
    for (i, o) in m.input_outlets().unwrap().iter().enumerate() {
        println!("in{i}: {:?} {:?}", m.node(o.node).name, m.outlet_fact(*o).unwrap());
    }
    for o in m.output_outlets().unwrap().iter() {
        println!("out: {:?} {:?}", m.outlet_label(*o), m.outlet_fact(*o).unwrap());
    }
    let shape: Vec<usize> = std::env::args().skip(2).map(|s| s.parse().unwrap()).collect();
    if shape.len() == 4 {
        let r = m.with_input_fact(0, f32::fact(shape.clone()).into()).and_then(|m| m.into_optimized());
        match r {
            Ok(_) => println!("OK {shape:?}"),
            Err(e) => println!("BŁĄD {shape:?}: {e:#}"),
        }
    }
}
