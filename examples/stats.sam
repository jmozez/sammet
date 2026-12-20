#!/usr/bin/env sammet
# Descriptive statistics on vectors, with element-wise arithmetic and pipes.

# Tree heights (m) from a small field plot; one height is missing
let heights = [12.4, 15.1, 9.8, 18.2, 14.6, na, 11.3, 16.7, 13.9, 10.5]

print("n (with missing):", length(heights))
print("mean (missing kept):", mean(heights))

# Summaries with the missing value removed
print("mean:", round(mean(heights, na_rm = true), 3))
print("median:", median(heights, na_rm = true))
print("sd:", round(sd(heights, na_rm = true), 3))
print("var:", round(var(heights, na_rm = true), 3))
print("min:", min(heights, na_rm = true))
print("max:", max(heights, na_rm = true))
print("sum:", round(sum(heights, na_rm = true), 2))
print("range:", range(heights, na_rm = true))

# Element-wise arithmetic and scalar broadcasting
let diameters = [0.31, 0.42, 0.22, 0.55, 0.38, 0.40, 0.27, 0.48, 0.35, 0.25]
let ratio = heights / diameters
print("height / diameter:", round(ratio, 1))
print("heights in cm:", round(heights * 100))
print("tall trees:", heights > 15.0)

# Keep only the observed values
fn drop_na(x: Vec<Float>) -> Vec<Float> {
    let mut kept: Vec<Float> = []
    for v in x {
        if v != na {
            kept.push(v)
        }
    }
    kept
}

# z-score normalisation: centre on the mean, scale by the standard deviation
fn zscore(x: Vec<Float>) -> Vec<Float> {
    (x - mean(x)) / sd(x)
}

let observed = heights |> drop_na()
print("observed n:", length(observed))

let z = observed |> zscore() |> round(3)
print("z-scores:", z)
print("mean of z:", observed |> zscore() |> mean() |> round(10))
print("sd of z:", observed |> zscore() |> sd() |> round(10))

# Pipes chain summaries naturally
observed |> max() |> print()
