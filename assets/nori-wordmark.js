// Generates the README wordmark banners (assets/nori-wordmark-{dark,light}.svg)
// from the TUI letter geometry in
// nori-rs/tui-components/src/onigiri/word/letters.rs: rounded-line n, o, r, i,
// with a looping diagonal shine and a glowing green dot.
// Run: node assets/nori-wordmark.js
const fs = require("fs");
const H = 120,
  SW = 15,
  R = 26; // letter height, stroke, corner radius
const wn = 0.8 * H,
  wr = 0.48 * H,
  gap = H / 5;
const W = 2 * wn + wr + 3 * gap; // word width (i is a line)
const PADX = 40,
  PADTOP = 70,
  PADBOT = 40;
const VW = Math.round(W + 2 * PADX),
  VH = Math.round(H + PADTOP + PADBOT);
const x0 = PADX,
  top = PADTOP,
  bot = PADTOP + H,
  s = SW / 2;
const t = top + s,
  b = bot - s;
const xn = x0 + s,
  xo = x0 + wn + gap + s,
  xr = x0 + 2 * wn + 2 * gap + s,
  xi = x0 + 2 * wn + wr + 3 * gap;
const n = `M${xn},${b} V${t + R} Q${xn},${t} ${xn + R},${t} H${xn + wn - SW - R} Q${xn + wn - SW},${t} ${xn + wn - SW},${t + R} V${b}`;
const ow = wn - SW;
const o = `M${xo + R},${t} H${xo + ow - R} Q${xo + ow},${t} ${xo + ow},${t + R} V${b - R} Q${xo + ow},${b} ${xo + ow - R},${b} H${xo + R} Q${xo},${b} ${xo},${b - R} V${t + R} Q${xo},${t} ${xo + R},${t} Z`;
const r = `M${xr},${b} V${t + R} Q${xr},${t} ${xr + R},${t} H${xr + wr - SW}`;
const i = `M${xi},${t + H * 0.12} V${b}`;
const dotY = top - H * 0.28,
  dotR = SW * 0.78;
const PERIOD = 5; // seconds
const variants = {
  dark: { ink: "#C1C7CD", hi: "#FFFFFF", tint: "#9BE5B0", green: "#42BE65" },
  light: { ink: "#2B2F36", hi: "#8A8F98", tint: "#2C6B41", green: "#2E9E4F" },
};
for (const [name, c] of Object.entries(variants)) {
  const band = VW * 2; // gradient period; translate one full period per loop
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${VW} ${VH}" width="${VW}" height="${VH}" role="img" aria-label="nori">
<title>nori</title>
<defs>
<linearGradient id="shine" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="${band}" y2="${band * 0.18}" spreadMethod="repeat">
<stop offset="0" stop-color="${c.ink}"/><stop offset="0.36" stop-color="${c.ink}"/>
<stop offset="0.44" stop-color="${c.tint}"/><stop offset="0.48" stop-color="${c.hi}"/><stop offset="0.52" stop-color="${c.tint}"/>
<stop offset="0.6" stop-color="${c.ink}"/><stop offset="1" stop-color="${c.ink}"/>
<animateTransform attributeName="gradientTransform" type="translate" from="${-band} 0" to="0 0" dur="${PERIOD}s" repeatCount="indefinite"/>
</linearGradient>
<filter id="glow" x="-200%" y="-200%" width="500%" height="500%"><feGaussianBlur stdDeviation="${SW * 0.9}"/></filter>
</defs>
<g fill="none" stroke="url(#shine)" stroke-width="${SW}" stroke-linecap="round" stroke-linejoin="round">
<path d="${n}"/><path d="${o}"/><path d="${r}"/><path d="${i}"/>
</g>
<circle cx="${xi}" cy="${dotY}" r="${dotR * 1.6}" fill="${c.green}" filter="url(#glow)" opacity="0.35">
<animate attributeName="opacity" values="0.2;0.6;0.2" dur="${PERIOD}s" repeatCount="indefinite" calcMode="spline" keyTimes="0;0.5;1" keySplines="0.45 0 0.55 1;0.45 0 0.55 1"/>
</circle>
<circle cx="${xi}" cy="${dotY}" r="${dotR}" fill="${c.green}"/>
</svg>
`;
  fs.writeFileSync(
    require("path").join(__dirname, `nori-wordmark-${name}.svg`),
    svg,
  );
  console.log(name, VW, VH, svg.length);
}
