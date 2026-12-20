#!/usr/bin/env sammet
# Random walk with a simple, fully reproducible generator (illustration only).
# This is the worked example from Appendix B of docs/language-spec.md.

fn next_state(state: Int) -> Int {
    (state * 1103515245 + 12345) % 2147483648
}

fn to_unit(state: Int) -> Float {
    state / 2147483648           # `/` always gives a Float
}

fn simulate(steps: Int, seed: Int) -> Vec<Float> {
    let mut state = seed
    let mut path = [0.0]
    for i in 1..steps {
        state = next_state(state)
        let step = if to_unit(state) < 0.5 { -1.0 } else { 1.0 }
        path.push(path[i - 1] + step)
    }
    path
}

let path = simulate(1000, seed = 42)

print("steps:", length(path))                  # -> steps: 1000
print("mean position:", round(mean(path), 2))
print("spread:", round(sd(path), 2))
print("range:", range(path))

# element-wise arithmetic, broadcasting and missing values
let heights = [12.1, na, 15.4, 9.8]
print(heights * 2)                             # -> [24.2, na, 30.8, 19.6]
print(mean(heights))                           # -> na
print(round(mean(heights, na_rm = true), 2))   # -> 12.43
print(heights != na)                           # -> [true, false, true, true]

# pipe
heights |> max(na_rm = true) |> print()        # -> 15.4
