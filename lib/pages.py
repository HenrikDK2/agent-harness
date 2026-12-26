"""Page complete logical log rows under both the text and JSON wire caps."""
from collections.abc import Iterable, Iterator
from itertools import islice
import json


class BudgetTooSmall(ValueError):
    """The page cannot fit a row or a partial row with its continuation."""


def physical(text: str) -> list[str]:
    lines = text.split("\n")
    if not lines[-1]:
        lines.pop()
    return lines


def page(rows: Iterable[str], offset: int, limit: int, budget: int, machine: bool,
         column: int = 0) -> Iterator[str]:
    def cost(line: str) -> int:
        if machine:
            return len(json.dumps(line, ensure_ascii=False).encode())  # quotes cost as much as escaped LF
        return len(line.encode()) + 1

    if limit <= 0:
        return
    overhead = len(b'{"text":"","truncated":false}\n') if machine else 0
    budget -= overhead
    if column < 0:
        raise ValueError("negative column")
    stream = iter(islice(rows, offset, None))
    row = next(stream, None)
    count = 0
    while row is not None:
        if column and column >= len(row):
            raise ValueError("column outside row")
        row = row[column:]
        following = next(stream, None)
        cursor = f"next --offset {offset+count+1}"
        size = cost(row)
        full_row = size + (cost(cursor) if following is not None else 0)
        if full_row > budget:
            if count:
                yield f"next --offset {offset+count}"
                return
            # A single row may exceed even the maximum budget. Continue inside it.
            lo, hi = 0, min(len(row), budget)
            while lo < hi:
                mid = (lo+hi+1)//2
                marker = f"next --offset {offset} --column {column+mid}"
                if cost(row[:mid])+cost(marker) <= budget:
                    lo = mid
                else:
                    hi = mid-1
            if not lo:
                first_chunk = cost(row[:1])+cost(f"next --offset {offset} --column {column+1}")
                minimum = min(full_row, first_chunk) + overhead
                raise BudgetTooSmall(f"increase --budget BYTES (minimum {minimum})")
            yield row[:lo]
            yield f"next --offset {offset} --column {column+lo}"
            return
        yield row
        count += 1
        if following is not None and count >= min(limit,398):
            yield cursor
            return
        budget -= size
        column = 0
        row = following
