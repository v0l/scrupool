export function sparklinePath(values: number[], width: number, height: number, pad = 2): string {
  if (values.length < 2) return '';
  const max = Math.max(...values);
  const top = max > 0 ? max : 1;
  const step = (width - pad * 2) / (values.length - 1);
  return values
    .map((v, i) => {
      const x = pad + i * step;
      const y = height - pad - (v / top) * (height - pad * 2);
      return `${i === 0 ? 'M' : 'L'}${x.toFixed(1)} ${y.toFixed(1)}`;
    })
    .join(' ');
}
