# Renderer check

Inline math such as $E = mc^2$, $\frac{a}{b}$, and `\(a^2 + b^2 = c^2\)` should
sit on the baseline. Prices like $5 and $10 must stay literal text.

$$
\int_{0}^{\infty} e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}
$$

\[
\begin{aligned}
\nabla \cdot \mathbf{E} &= \frac{\rho}{\varepsilon_0} \\
\nabla \times \mathbf{B} &= \mu_0 \mathbf{J} + \mu_0\varepsilon_0 \frac{\partial \mathbf{E}}{\partial t}
\end{aligned}
\]

A matrix and cases:

$$
A = \begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}, \qquad
f(x) = \begin{cases} x & x \ge 0 \\ -x & x < 0 \end{cases}
$$

## GFM

| Feature      | Status | Notes                     |
| :----------- | :----: | ------------------------: |
| Tables       |   ✅   | alignment and inline math |
| Task lists   |   ✅   | disabled boxes            |
| Footnotes    |   ✅   | see below[^1]             |

- [x] Streaming updates
- [ ] Thinking blocks
- [ ] Image attachments

> Blockquotes keep their shape, **even with bold** and `inline code`.

1. First
2. Second
   - nested
   - items

[^1]: Footnotes render at the end of the message.

## Code

```rust
use std::sync::Arc;

fn main() {
    let values: Vec<u64> = (1..=10).map(|n| n * n).collect();
    println!("{values:?}");
}
```

```python
def softmax(xs):
    m = max(xs)
    exps = [math.exp(x - m) for x in xs]
    total = sum(exps)
    return [e / total for e in exps]
```

```js
const response = await fetch("/api/chat", {
  method: "POST",
  headers: { "content-type": "application/json" },
  body: JSON.stringify({ model, messages, stream: true }),
});
```

```
unknown language stays plain
```

A [link to the KaTeX docs](https://katex.org/docs/supported.html).
