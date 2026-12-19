#!/usr/bin/env python3
"""Simulations behind 001 and 002. No input files."""
import random
from math import comb

LEAD_DAYS = [1, 0, 3, 4, 0, 2, 2, 7, 0, 1, 4]  # ruru PRs merged per lead day, 2026-12-05 to 12-19


def sign_test(wins, losses):
    n = wins + losses
    return n > 0 and 2 * sum(comb(n, k) for k in range(max(wins, losses), n + 1)) / 2**n <= 0.05


def replay_power(tasks, old, new, shared=0.5, runs=4000):
    found = 0
    for _ in range(runs):
        wins = losses = 0
        for _ in range(tasks):
            a = random.random()
            b = a if random.random() < shared else random.random()
            wins += b < new and a >= old
            losses += a < old and b >= new
        found += wins > losses and sign_test(wins, losses)
    return found / runs


def more_than_two_of_15(rate):
    return 1 - sum(comb(15, k) * rate**k * (1 - rate) ** (15 - k) for k in range(3))


random.seed(0)
means = [sum(2 * x for x in random.choices(LEAD_DAYS, k=5)) / 5 for _ in range(20000)]
print(f"001: true doubling rejected by 'below 4.5 a day': {sum(m < 4.5 for m in means) / len(means):.0%}")
for rate in (0.08, 0.2, 0.33):
    print(f"001: alarm fires at a true failure rate of {rate:.0%}: {more_than_two_of_15(rate):.0%}")
for tasks in (10, 20, 30, 51):
    print(f"002: {tasks} tasks, 60% to 80%: {replay_power(tasks, 0.6, 0.8):.0%}, 60% to 90%: {replay_power(tasks, 0.6, 0.9):.0%}")
