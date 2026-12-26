//! Damped Newton iterations with multiple initial composition profiles.
use super::column::{evaluate, result, seed};
use super::{norm, Budget};
use exa_model::{DistillationResult, DistillationSpec};

const MAX_ITERATIONS: usize = 70;
const TOLERANCE: f64 = 2e-10;

pub(super) fn solve_column(
    spec: &DistillationSpec,
    feed_h: f64,
    budget: &Budget<'_>,
) -> Result<DistillationResult, String> {
    let mut iterations = 0;
    let mut last_error = String::from("MESH equations did not converge");
    for spread in [0.65, 0.35, 0.9, 0.1] {
        budget.check()?;
        let mut variables = seed(spec, feed_h, spread, budget)?;
        for _ in 0..MAX_ITERATIONS {
            budget.check()?;
            iterations += 1;
            let state = match evaluate(spec, &variables, feed_h, budget) {
                Ok(s) => s,
                Err(e) => {
                    last_error = e;
                    break;
                }
            };
            if norm(&state.residual) < TOLERANCE {
                return Ok(result(spec, &state, iterations));
            }
            let step = match newton_step(spec, &variables, feed_h, &state.residual, budget) {
                Ok(step) => step,
                Err(e) => {
                    last_error = e;
                    break;
                }
            };
            let mut alpha = 1.0f64.min(3.0 / norm(&step));
            let mut accepted = false;
            for _ in 0..18 {
                budget.check()?;
                let trial: Vec<_> = variables
                    .iter()
                    .zip(&step)
                    .map(|(x, dx)| x + alpha * dx)
                    .collect();
                if let Ok(next) = evaluate(spec, &trial, feed_h, budget) {
                    if norm(&next.residual) < norm(&state.residual) * (1.0 - 1e-4 * alpha) {
                        variables = trial;
                        accepted = true;
                        break;
                    }
                }
                alpha *= 0.5;
            }
            if !accepted {
                last_error = "MESH line search stalled; specifications may lie outside the supported operating domain".into();
                break;
            }
        }
    }
    budget.check()?;
    Err(last_error)
}

fn newton_step(
    spec: &DistillationSpec,
    variables: &[f64],
    feed_h: f64,
    residual: &[f64],
    budget: &Budget<'_>,
) -> Result<Vec<f64>, String> {
    let n = variables.len();
    let mut matrix = vec![vec![0.0; n]; n];
    for col in 0..n {
        let mut trial = variables.to_vec();
        let mut delta = 2e-5;
        trial[col] += delta;
        let shifted = match evaluate(spec, &trial, feed_h, budget) {
            Ok(s) => s,
            Err(_) => {
                delta = -delta;
                trial[col] = variables[col] + delta;
                evaluate(spec, &trial, feed_h, budget)?
            }
        };
        for (row, values) in matrix.iter_mut().enumerate() {
            values[col] = (shifted.residual[row] - residual[row]) / delta;
        }
    }
    linear_solve(matrix, residual.iter().map(|r| -r).collect())
        .ok_or_else(|| "singular MESH Jacobian near a dry tray or pinch".into())
}

fn linear_solve(mut matrix: Vec<Vec<f64>>, mut rhs: Vec<f64>) -> Option<Vec<f64>> {
    let n = rhs.len();
    for col in 0..n {
        let row =
            (col..n).max_by(|a, b| matrix[*a][col].abs().total_cmp(&matrix[*b][col].abs()))?;
        if matrix[row][col].abs() < 1e-12 {
            return None;
        }
        matrix.swap(col, row);
        rhs.swap(col, row);
        let pivot = matrix[col][col];
        for value in &mut matrix[col][col..] {
            *value /= pivot;
        }
        rhs[col] /= pivot;
        let pivot_rhs = rhs[col];
        let (completed, remaining) = matrix.split_at_mut(col + 1);
        let pivot_row = &completed[col];
        for (row, row_rhs) in remaining.iter_mut().zip(&mut rhs[col + 1..]) {
            let factor = row[col];
            for (value, pivot_value) in row[col + 1..].iter_mut().zip(&pivot_row[col + 1..]) {
                *value -= factor * pivot_value;
            }
            *row_rhs -= factor * pivot_rhs;
        }
    }
    for col in (0..n).rev() {
        for row in 0..col {
            rhs[row] -= matrix[row][col] * rhs[col];
        }
    }
    rhs.iter().all(|v| v.is_finite()).then_some(rhs)
}

#[cfg(test)]
mod tests {
    use super::linear_solve;

    #[test]
    fn pivoting_handles_row_swaps_and_rejects_singular_or_nonfinite_steps() {
        assert_eq!(
            linear_solve(vec![vec![0.0, 1.0], vec![2.0, 1.0]], vec![3.0, 5.0]),
            Some(vec![1.0, 3.0])
        );
        assert!(linear_solve(vec![vec![1.0, 2.0], vec![2.0, 4.0]], vec![1.0, 2.0]).is_none());
        assert!(linear_solve(vec![vec![1e-13]], vec![1.0]).is_none());
        assert_eq!(
            linear_solve(vec![vec![1e-12]], vec![1e-12]),
            Some(vec![1.0])
        );
        assert!(linear_solve(vec![vec![1.0]], vec![f64::INFINITY]).is_none());
    }
}
