#!/usr/bin/env python3
"""Pure-Python unit tests for BEN3 state_dict remapping and batch slicing."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from compat import BACKGROUNDS, BACKGROUND_RGB, batch_slices, remap_state_dict  # noqa: E402


class RemapStateDictTests(unittest.TestCase):
    def test_remaps_transformers_v4_encoder_keys_to_v5_model_prefix(self):
        model_keys = {
            "encoder.model.embeddings.cls_token",
            "encoder.model.layer.0.norm1.weight",
            "seg_head.projects.0.weight",
        }
        ckpt = {
            "encoder.embeddings.cls_token": "cls",
            "encoder.layer.0.norm1.weight": "norm",
            "seg_head.projects.0.weight": "proj",
        }
        remapped = remap_state_dict(ckpt, model_keys)
        self.assertEqual(
            remapped,
            {
                "encoder.model.embeddings.cls_token": "cls",
                "encoder.model.layer.0.norm1.weight": "norm",
                "seg_head.projects.0.weight": "proj",
            },
        )

    def test_remaps_transformers_v5_encoder_keys_back_to_v4(self):
        model_keys = {
            "encoder.layer.0.norm1.weight",
            "seg_head.projects.0.weight",
        }
        ckpt = {
            "encoder.model.layer.0.norm1.weight": "norm",
            "seg_head.projects.0.weight": "proj",
        }
        remapped = remap_state_dict(ckpt, model_keys)
        self.assertEqual(
            remapped,
            {
                "encoder.layer.0.norm1.weight": "norm",
                "seg_head.projects.0.weight": "proj",
            },
        )

    def test_preserves_already_matching_and_unknown_keys(self):
        model_keys = {"encoder.layer.0.weight", "seg_head.weight"}
        ckpt = {"encoder.layer.0.weight": 1, "seg_head.weight": 2, "extra.key": 3}
        self.assertEqual(remap_state_dict(ckpt, model_keys), ckpt)


class BatchSlicesTests(unittest.TestCase):
    def test_splits_evenly_and_with_remainder(self):
        self.assertEqual(batch_slices(0, 4), [])
        self.assertEqual(batch_slices(3, 4), [(0, 3)])
        self.assertEqual(batch_slices(8, 4), [(0, 4), (4, 8)])
        self.assertEqual(batch_slices(10, 4), [(0, 4), (4, 8), (8, 10)])

    def test_rejects_non_positive_batch_size(self):
        with self.assertRaises(ValueError):
            batch_slices(4, 0)


class BackgroundsTests(unittest.TestCase):
    def test_every_non_transparent_background_has_rgb_tuple(self):
        self.assertEqual(BACKGROUNDS[0], "transparent")
        for bg in BACKGROUNDS[1:]:
            rgb = BACKGROUND_RGB[bg]
            self.assertEqual(len(rgb), 3)
            self.assertTrue(all(0.0 <= c <= 1.0 for c in rgb))


if __name__ == "__main__":
    unittest.main()
