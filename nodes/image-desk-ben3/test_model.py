#!/usr/bin/env python3
"""Torch unit tests for BEN3 foreground compositing and preprocessing. Run with ComfyUI's Python."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

try:
    import torch
except ImportError:
    torch = None

if torch is not None:
    from model import compose_foreground  # noqa: E402


@unittest.skipIf(torch is None, "torch is not installed for this Python")
class ComposeForegroundTests(unittest.TestCase):
    def test_transparent_returns_rgba_with_alpha_channel(self):
        img = torch.tensor([[[[1.0, 0.5, 0.25], [0.2, 0.4, 0.6]]]], dtype=torch.float32)  # [1, 1, 2, 3]
        mask = torch.tensor([[[1.0, 0.25]]], dtype=torch.float32)  # [1, 1, 2]
        out = compose_foreground(img, mask, "transparent")
        self.assertEqual(tuple(out.shape), (1, 1, 2, 4))
        self.assertTrue(torch.allclose(out[..., :3], img))
        self.assertTrue(torch.allclose(out[..., 3], mask))

    def test_solid_background_alpha_blends_rgb(self):
        img = torch.zeros((1, 2, 2, 3), dtype=torch.float32)
        mask = torch.tensor([[[1.0, 0.5], [0.0, 0.25]]], dtype=torch.float32)
        out = compose_foreground(img, mask, "white")
        self.assertEqual(tuple(out.shape), (1, 2, 2, 3))
        self.assertAlmostEqual(out[0, 0, 0, 0].item(), 0.0, places=5)
        self.assertAlmostEqual(out[0, 0, 1, 0].item(), 0.5, places=5)
        self.assertAlmostEqual(out[0, 1, 0, 0].item(), 1.0, places=5)
        self.assertAlmostEqual(out[0, 1, 1, 0].item(), 0.75, places=5)

    def test_rgba_input_drops_old_alpha_before_compositing(self):
        img = torch.ones((1, 1, 1, 4), dtype=torch.float32)
        img[..., 3] = 0.1
        mask = torch.tensor([[[0.8]]], dtype=torch.float32)
        out = compose_foreground(img, mask, "transparent")
        self.assertEqual(tuple(out.shape), (1, 1, 1, 4))
        self.assertAlmostEqual(out[0, 0, 0, 3].item(), 0.8, places=5)

    def test_rejects_unknown_background(self):
        img = torch.zeros((1, 1, 1, 3), dtype=torch.float32)
        mask = torch.zeros((1, 1, 1), dtype=torch.float32)
        with self.assertRaises(ValueError):
            compose_foreground(img, mask, "purple")


if __name__ == "__main__":
    unittest.main()
