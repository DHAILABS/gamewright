#!/bin/bash
# Rebuild the transparent splash artwork from the website's mark.
# Requires rsvg-convert and Liberation Sans.
set -eu
cd "$(dirname "$0")"
{
cat <<'SVG'
<svg xmlns="http://www.w3.org/2000/svg" width="1536" height="1440" viewBox="0 0 1536 1440">
<defs>
 <linearGradient id="title" x2="0.1" y2="1">
  <stop stop-color="#ffffff"/><stop offset="0.47" stop-color="#f4fdff"/><stop offset="1" stop-color="#b1d5e8"/>
 </linearGradient>
</defs>
<g transform="translate(567 267) scale(3.94)">
SVG
sed '1d;$d' ../../../../site/public/mark.svg
cat <<'SVG'
</g>
<g text-anchor="middle" font-family="Liberation Sans" font-weight="bold">
 <text x="780" y="135" font-size="47" letter-spacing="20" fill="#a3f3ec">MADE WITH</text>
 <text x="760" y="1145" font-size="269" letter-spacing="-17" fill="url(#title)">gamewright</text>
</g>
</svg>
SVG
} | rsvg-convert -o brand.png
