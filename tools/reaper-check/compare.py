"""Checks one format's REAPER renders (check.sh): silent before the first note, the notes sound, Slider 1's automation
silences the second, and the reopened project's render equals the first, sample for sample."""
import sys
import wave

out, format = sys.argv[1], sys.argv[2]
log = open(f"{out}/log.txt").read()
print(log, end="")


def frames(name):
    with wave.open(f"{out}/{name}.wav") as w:
        return w.getsampwidth(), w.getnchannels(), w.getframerate(), w.readframes(w.getnframes())


def peak(name, t0, t1):
    width, channels, rate, data = frames(name)
    step = width * channels
    part = data[int(t0 * rate) * step : int(t1 * rate) * step]
    return max((abs(int.from_bytes(part[i : i + width], "little", signed=True)) for i in range(0, len(part), width)), default=0) / 2 ** (8 * width - 1)


checks = [
    ("REAPER ran each step", "ERROR" not in log and log.count("done") == 2),
    ("silent before the first note (0 to 0.45 s)", peak("first", 0, 0.45) == 0),
    ("the first note sounds (0.5 to 0.9 s)", peak("first", 0.5, 0.9) > 0.05),
    ("without automation the second note sounds (1.7 to 2.5 s)", peak("noauto", 1.7, 2.5) > 0.05),
    ("Slider 1's automation silences it", peak("first", 1.7, 2.5) == 0),
    ("the reopened project renders the same, sample for sample", frames("first") == frames("second")),
]
failed = [name for name, ok in checks if not ok]
for name, ok in checks:
    print(f"{format}: {'ok' if ok else 'FAIL'}: {name}")
sys.exit(1 if failed else 0)
