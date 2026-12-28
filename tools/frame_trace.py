"""Read frame batches from the shared live JSONL trace."""
import json


def frame_reports(lines, *, growing=False):
    for line in lines:
        # A live writer may still be appending this record.
        if growing and not line.endswith("\n"):
            break
        row = json.loads(line)
        if row.get("kind") in ("transition", "transition_stage", "combat_refusal"):
            continue
        yield row
