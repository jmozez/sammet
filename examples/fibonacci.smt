#!/usr/bin/env sammet
# Fibonacci numbers: recursion, loops, if/else and building vectors.

# Recursive definition (clear but slow for large n)
fn fib_recursive(n: Int) -> Int {
    if n < 2 { n } else { fib_recursive(n - 1) + fib_recursive(n - 2) }
}

# Iterative version with a while loop
fn fib_iterative(n: Int) -> Int {
    let mut a = 0
    let mut b = 1
    let mut i = 0
    while i < n {
        let next = a + b
        a = b
        b = next
        i = i + 1
    }
    a
}

# Build the first n Fibonacci numbers with a for loop and push
fn fib_sequence(n: Int) -> Vec<Int> {
    let mut seq_out = [0, 1]
    for i in 2..n {
        seq_out.push(seq_out[i - 1] + seq_out[i - 2])
    }
    seq_out
}

print("fib_recursive(20):", fib_recursive(20))
print("fib_iterative(50):", fib_iterative(50))

let first = fib_sequence(15)
print("first 15:", first)
print("sum of first 15:", sum(first))

# Classify each number with if/else if/else
let mut evens = 0
let mut odds = 0
for f in first {
    if f == 0 {
        continue
    } else if f % 2 == 0 {
        evens = evens + 1
    } else {
        odds = odds + 1
    }
}
print("even:", evens, "odd:", odds)

# Ratios of consecutive terms approach the golden ratio
let golden = (1.0 + sqrt(5.0)) / 2.0
let mut ratios: Vec<Float> = []
for i in 1..length(first) - 1 {
    ratios.push(first[i + 1] / first[i])
}
print("last ratio:", round(ratios[length(ratios) - 1], 6))
print("golden ratio:", round(golden, 6))

# First Fibonacci number above one million, using break
let mut k = 0
while true {
    if fib_iterative(k) > 1000000 {
        break
    }
    k = k + 1
}
print("first term above one million: index", k, "value", fib_iterative(k))
