#!/usr/bin/env sammet
# Falling object with quadratic air drag, integrated with the explicit Euler method.
#
# Model: dv/dt = g - (k / m) * v^2, dy/dt = v (downwards positive).
# Values are in SI units (m, s, kg); unit checking arrives in a later stage.

let g = 9.81            # gravitational acceleration, m/s^2
let mass = 80.0         # skydiver mass, kg
let rho = 1.225         # air density at sea level, kg/m^3
let cd = 1.0            # drag coefficient, belly-down
let area = 0.7          # frontal area, m^2
let k = 0.5 * rho * cd * area

fn acceleration(v: Float) -> Float {
    g - (k / mass) * v * abs(v)
}

fn terminal_velocity() -> Float {
    sqrt(mass * g / k)
}

# One explicit Euler step for velocity
fn euler_step(v: Float, dt: Float) -> Float {
    v + acceleration(v) * dt
}

let dt = 0.01           # time step, s
let steps = 3000        # number of steps, so 30 s of simulated time

let mut times = [0.0]
let mut velocity = [0.0]
let mut distance = [0.0]

let mut i = 0
while i < steps {
    let v = velocity[i]
    let v_next = euler_step(v, dt)
    times.push(times[i] + dt)
    velocity.push(v_next)
    # trapezoidal rule for the distance fallen in this step
    distance.push(distance[i] + 0.5 * (v + v_next) * dt)
    i = i + 1
}

let n = length(velocity)
let v_term = terminal_velocity()

print("time steps:", n - 1)
print("terminal velocity (analytic):", round(v_term, 3), "m/s")
print("velocity at 30 s (Euler):", round(velocity[n - 1], 3), "m/s")
print("distance fallen in 30 s:", round(distance[n - 1], 1), "m")

# Time to reach 95% of terminal velocity
let mut t95 = -1.0
for j in 0..n {
    if velocity[j] >= 0.95 * v_term {
        t95 = times[j]
        break
    }
}
print("time to 95% of terminal velocity:", round(t95, 2), "s")

# Sample every 5 s and summarise
let mut sample_t: Vec<Float> = []
let mut sample_v: Vec<Float> = []
for j in 0..n {
    if j % 500 == 0 {
        sample_t.push(times[j])
        sample_v.push(velocity[j])
    }
}
print("sample times:", round(sample_t, 1))
print("sample velocities:", round(sample_v, 2))

# Relative error against terminal velocity and velocity summary
let rel_err = abs(velocity[n - 1] - v_term) / v_term
print("relative error at 30 s:", round(rel_err, 6))
print("mean velocity:", round(mean(velocity), 3), "m/s")
print("max velocity:", round(max(velocity), 3), "m/s")
print("sd of velocity:", round(sd(velocity), 3), "m/s")
