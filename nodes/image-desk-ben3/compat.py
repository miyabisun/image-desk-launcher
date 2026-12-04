"""Pure-Python helpers for BEN3 checkpoint key compatibility and batch slicing."""

from __future__ import annotations

from typing import Iterable, Mapping, TypeVar

T = TypeVar("T")

BACKGROUNDS: tuple[str, ...] = ("transparent", "white", "black", "green")
BACKGROUND_RGB: dict[str, tuple[float, float, float]] = {
    "white": (1.0, 1.0, 1.0),
    "black": (0.0, 0.0, 0.0),
    "green": (0.0, 1.0, 0.0),
}
PRECISIONS: tuple[str, ...] = ("fp16", "fp32")


def remap_state_dict(
    state_dict: Mapping[str, T],
    model_keys: Iterable[str],
) -> dict[str, T]:
    """Align BEN3 DINOv3 encoder keys across transformers 4.x (`encoder.*`) and 5.x (`encoder.model.*`)."""
    targets = set(model_keys)
    remapped: dict[str, T] = {}
    for key, value in state_dict.items():
        if key in targets:
            remapped[key] = value
        elif key.startswith("encoder.") and ("encoder.model." + key[len("encoder."):]) in targets:
            remapped["encoder.model." + key[len("encoder."):]] = value
        elif key.startswith("encoder.model.") and ("encoder." + key[len("encoder.model."):]) in targets:
            remapped["encoder." + key[len("encoder.model."):]] = value
        else:
            remapped[key] = value
    return remapped


def batch_slices(total: int, batch_size: int) -> list[tuple[int, int]]:
    """Split `total` items into contiguous `(start, end)` chunks of at most `batch_size`."""
    if batch_size <= 0:
        raise ValueError("batch_size must be > 0")
    if total <= 0:
        return []
    return [(i, min(i + batch_size, total)) for i in range(0, total, batch_size)]
