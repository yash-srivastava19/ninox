# 003: gates on battery and on mains power

Status: observed in past runs, 2026-12-19. One controlled check is left.

## Result

Gates take about four times as long on battery. For the four gates that every PR runs, the medians add up to 2.5 minutes on mains power and 9.6 minutes on battery.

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

Past runs weren't assigned at random, so other work on the machine could explain part of the gap. The check is to run `./x check` on one commit in the order mains, battery, battery, mains, with nothing else running. Prediction: battery takes at least 2.5 times as long. A third arm, battery with the `balanced` profile, shows whether the profile or the battery is the limit.

## What it changes

- Compare gate times only within one power source.
- A merge with every gate can pass autoland's 45-minute limit on battery.
- Splitting the merge lock between gates is worth less than this. Of 67 logged check or ship calls since 2026-11-28, 5 arrived during a logged merge.
