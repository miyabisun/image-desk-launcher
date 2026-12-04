"""BEN3 Remove Background — ComfyUI node for PramaLLC/BEN3 foreground segmentation.

Loads `models/ben3/ben3.pth` under ComfyUI's ModelPatcher lifecycle so `/free` releases VRAM cleanly.
"""

from __future__ import annotations

import os
import sys
from pathlib import Path

import torch
from typing_extensions import override

import comfy.model_management as mm
import comfy.model_patcher
import comfy.utils
import folder_paths
from comfy_api.latest import ComfyExtension, io

_DIR = str(Path(__file__).resolve().parent)
if _DIR not in sys.path:
    sys.path.insert(0, _DIR)

from compat import BACKGROUNDS, PRECISIONS  # noqa: E402
from model import compose_foreground, load_ben3_model, predict_masks  # noqa: E402

FOLDER_KEY = "ben3"
DEFAULT_MODEL = "ben3.pth"
ACTIVATION_BYTES_PER_IMAGE = 1024 * 1024 * 1024  # ~1.0 GiB per image at 1024x1024

folder_paths.add_model_folder_path(FOLDER_KEY, os.path.join(folder_paths.models_dir, FOLDER_KEY))
if FOLDER_KEY not in folder_paths.folder_names_and_paths:
    folder_paths.folder_names_and_paths[FOLDER_KEY] = (
        [os.path.join(folder_paths.models_dir, FOLDER_KEY)],
        {".pth", ".pt", ".safetensors"},
    )
else:
    paths, exts = folder_paths.folder_names_and_paths[FOLDER_KEY]
    folder_paths.folder_names_and_paths[FOLDER_KEY] = (paths, set(exts) | {".pth", ".pt", ".safetensors"})

_PATCHER_CACHE: dict[tuple[str, str], comfy.model_patcher.ModelPatcher] = {}


def _available_models() -> list[str]:
    # The files that are there alone, as ComfyUI's own loaders list theirs: a client that reads
    # the choices (image-desk asks /object_info) sees the model missing until it is placed.
    return folder_paths.get_filename_list(FOLDER_KEY)


def _get_patcher(model_name: str, precision: str) -> comfy.model_patcher.ModelPatcher:
    path = folder_paths.get_full_path_or_raise(FOLDER_KEY, model_name)
    device = mm.get_torch_device()
    use_fp16 = precision == "fp16" and device.type == "cuda"
    key = (path, "fp16" if use_fp16 else "fp32")
    patcher = _PATCHER_CACHE.get(key)
    if patcher is not None:
        return patcher

    dtype = torch.float16 if use_fp16 else torch.float32
    model = load_ben3_model(path, dtype=dtype)
    patcher_cls = getattr(comfy.model_patcher, "CoreModelPatcher", comfy.model_patcher.ModelPatcher)
    patcher = patcher_cls(model, load_device=device, offload_device=mm.unet_offload_device())
    _PATCHER_CACHE.clear()
    _PATCHER_CACHE[key] = patcher
    return patcher


class BEN3RemoveBackground(io.ComfyNode):
    @classmethod
    def define_schema(cls):
        return io.Schema(
            node_id="BEN3RemoveBackground",
            display_name="BEN3 Remove Background",
            category="image/background",
            search_aliases=["remove background", "rmbg", "ben3", "cutout", "matting"],
            description="Extract foreground RGBA and alpha mask using PramaLLC/BEN3 (DINOv3 + DPT).",
            inputs=[
                io.Image.Input("image"),
                io.Combo.Input("model_name", options=_available_models(), default=DEFAULT_MODEL),
                io.Combo.Input("background", options=list(BACKGROUNDS), default="transparent"),
                io.Int.Input("batch_size", default=4, min=1, max=16),
                io.Combo.Input("precision", options=list(PRECISIONS), default="fp16"),
            ],
            outputs=[
                io.Image.Output(display_name="image"),
                io.Mask.Output(display_name="mask"),
            ],
        )

    @classmethod
    def execute(cls, image, model_name, background, batch_size, precision) -> io.NodeOutput:
        patcher = _get_patcher(model_name, precision)
        device = patcher.load_device
        use_fp16 = precision == "fp16" and device.type == "cuda"
        eff_batch = min(int(batch_size), int(image.shape[0]))
        mm.load_models_gpu([patcher], memory_required=ACTIVATION_BYTES_PER_IMAGE * max(eff_batch, 1))
        pbar = comfy.utils.ProgressBar(int(image.shape[0]))
        masks = predict_masks(
            patcher.model,
            image,
            device=device,
            use_fp16=use_fp16,
            batch_size=int(batch_size),
            on_progress=pbar.update,
        )
        fg = compose_foreground(image, masks, background=background)
        return io.NodeOutput(fg, masks)


class BEN3Extension(ComfyExtension):
    @override
    async def get_node_list(self) -> list[type[io.ComfyNode]]:
        return [BEN3RemoveBackground]


async def comfy_entrypoint() -> BEN3Extension:
    return BEN3Extension()
