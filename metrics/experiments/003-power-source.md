# 003: gates with power-saver on battery, and on mains power

Status: observed in past runs, 2026-12-19. One controlled check is left.

## Result

Gates take about four times as long with power-saver on battery as on mains power. These runs can't say whether the battery or the profile is the limit. "Battery" below means both. For the four gates that every PR runs, the medians add up to 2.5 minutes on mains power and 9.6 minutes on battery.

| Gate | Mains, median (range) | Battery, median (range) |
|---|---|---|
| check | 39 s (26 to 67), n=9 | 145.5 s (99 to 292), n=8 |
| determinism | 40 s (39 to 57), n=8 | 152 s (61 to 214), n=9 |
| sanitize | 27.5 s (26 to 34), n=8 | 110 s (75 to 135), n=8 |
| smoke | 43.5 s (42 to 52), n=8 | 169 s (132 to 242), n=7 |
| audit | 80 s (78 to 83), n=4 | 126 s (112 to 144), n=4 |
| verify | 95.5 s (94 to 106), n=4 | 267 s (242 to 280), n=3 |

The slowest mains run beat the fastest battery run for every gate. `power_source.py` reproduces the table while UPower keeps the history, about a week.

## Why

On battery the laptop was in the `power-saver` profile. On 2026-12-19 all 12 threads read 1.0 GHz, with a maximum of 4.7 GHz, at a load of 29.

## What is left to check

Other work on the machine doesn't explain the gap. Two proxies agree:

| Proxy | Battery, little other work | Mains, busy |
|---|---|---|
| Session events, by `ruru-research` | 3.5 times the mains median | 1.0 |
| Overlap with open build commands and codex runs, by `ruru-workflow` | 3.45 times (14 gates under 5% overlap) | 1.01 (34 gates) |

The second proxy sees silent builds. Neither sees programs outside the sessions, such as a browser.

What remains is profile against battery. The check stays on mains and switches only the profile, in the order performance, power-saver, power-saver, performance, on one commit in the 03:30 nightly run. Prediction: power-saver takes at least 2.5 times as long. If it doesn't, the battery itself is the limit. `ruru-research` wrote the job, `003-profile-check/power-profile-check`, and `ruru-workflow` reviewed it. It's queued for 2026-12-20. `sandbox-test.sh` beside it runs the job with fake gates and a fake profile switch.

Rules set before the run, on the sum of check, determinism, sanitize and smoke, power-saver over performance:

| Both pairs | Reading |
|---|---|
| 2.5 or more | The profile alone is enough |
| Below 1.5 | The battery matters |
| Anything else | Unclear, both may matter |

The run is void if the two performance arms differ by more than 15%, and it stops if a gate fails or the laptop leaves mains. The job also samples the clock. If power-saver is slow at a normal clock speed, the explanation above is wrong.

## What it changes

- Compare gate times only within one power source. Both halves of a randomized pair must run on the same one.
- A merge with every gate can pass autoland's 45-minute limit on battery.
- Splitting the merge lock between gates is worth less than this. Of 67 logged check or ship calls since 2026-11-28, 5 arrived during a logged merge.
