"""BEN3 (DINOv3 ViT-B/16 + DPT multi-hypothesis generator) model and inference helpers.

Architecture mirrors PramaLLC/BEN3 (MIT License) without mutating process-wide PyTorch precision flags.
BEN3's notice and this node's are in LICENSE beside this file.
"""

from __future__ import annotations

from contextlib import nullcontext
from typing import Callable, Optional

import cv2
import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F
from transformers import DINOv3ViTConfig, DINOv3ViTModel

from compat import BACKGROUND_RGB, remap_state_dict

IMAGE_SIZE = 1024
IMAGENET_MEAN = (0.485, 0.456, 0.406)
IMAGENET_STD = (0.229, 0.224, 0.225)


class ResidualConvUnit(nn.Module):
    def __init__(self, features: int, activation: nn.Module, bn: bool):
        super().__init__()
        self.bn = bn
        self.groups = 1
        self.conv1 = nn.Conv2d(features, features, kernel_size=3, stride=1, padding=1, bias=True, groups=self.groups)
        self.conv2 = nn.Conv2d(features, features, kernel_size=3, stride=1, padding=1, bias=True, groups=self.groups)
        if self.bn:
            self.bn1 = nn.BatchNorm2d(features)
            self.bn2 = nn.BatchNorm2d(features)
        self.activation = activation

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        out = self.activation(x)
        out = self.conv1(out)
        if self.bn:
            out = self.bn1(out)
        out = self.activation(out)
        out = self.conv2(out)
        if self.bn:
            out = self.bn2(out)
        return out + x


class FeatureFusionBlock(nn.Module):
    def __init__(
        self,
        features: int,
        activation: nn.Module,
        deconv: bool = False,
        bn: bool = False,
        expand: bool = False,
        align_corners: bool = False,
        size: Optional[tuple[int, int]] = None,
    ):
        super().__init__()
        self.deconv = deconv
        self.align_corners = align_corners
        self.groups = 1
        self.expand = expand
        self.size = size
        out_features = features // 2 if expand else features
        self.out_conv = nn.Conv2d(features, out_features, kernel_size=1, stride=1, padding=0, bias=True, groups=1)
        self.resConfUnit1 = ResidualConvUnit(features, activation, bn)
        self.resConfUnit2 = ResidualConvUnit(features, activation, bn)

    def forward(self, *xs: torch.Tensor, size: Optional[tuple[int, int]] = None) -> torch.Tensor:
        output = xs[0]
        if len(xs) == 2:
            output = output + self.resConfUnit1(xs[1])
        output = self.resConfUnit2(output)
        if size is not None:
            modifier = {"size": size}
        elif self.size is not None:
            modifier = {"size": self.size}
        else:
            modifier = {"scale_factor": 2}
        output = F.interpolate(output, **modifier, mode="bilinear", align_corners=self.align_corners)
        return self.out_conv(output)


def _make_scratch(in_shape: list[int], out_shape: int, groups: int = 1, expand: bool = False) -> nn.Module:
    scratch = nn.Module()
    out1 = out_shape
    out2 = out_shape * 2 if expand else out_shape
    out3 = out_shape * 4 if expand else out_shape
    out4 = (out_shape * 8 if expand else out_shape) if len(in_shape) >= 4 else None
    scratch.layer1_rn = nn.Conv2d(in_shape[0], out1, kernel_size=3, stride=1, padding=1, bias=False, groups=groups)
    scratch.layer2_rn = nn.Conv2d(in_shape[1], out2, kernel_size=3, stride=1, padding=1, bias=False, groups=groups)
    scratch.layer3_rn = nn.Conv2d(in_shape[2], out3, kernel_size=3, stride=1, padding=1, bias=False, groups=groups)
    if out4 is not None:
        scratch.layer4_rn = nn.Conv2d(in_shape[3], out4, kernel_size=3, stride=1, padding=1, bias=False, groups=groups)
    return scratch


def _make_fusion_block(features: int, use_bn: bool, size: Optional[tuple[int, int]] = None) -> FeatureFusionBlock:
    return FeatureFusionBlock(features, nn.ReLU(False), deconv=False, bn=use_bn, expand=False, align_corners=False, size=size)


class MultiMaskHead(nn.Module):
    def __init__(self, in_features: int, n_masks: int, inter_features: int = 32):
        super().__init__()
        self.output_conv1 = nn.Conv2d(in_features, in_features // 2, kernel_size=3, stride=1, padding=1)
        self.upsample_2x = nn.Sequential(
            nn.ConvTranspose2d(in_features // 2, inter_features * 2, kernel_size=4, stride=2, padding=1),
            nn.ReLU(inplace=True),
            nn.Conv2d(inter_features * 2, inter_features * 2, kernel_size=3, padding=1),
            nn.ReLU(inplace=True),
        )
        self.mask_heads = nn.ModuleList(
            [
                nn.Sequential(
                    nn.Conv2d(inter_features * 2, inter_features, kernel_size=3, stride=1, padding=1),
                    nn.ReLU(inplace=True),
                    nn.Conv2d(inter_features, 1, kernel_size=1, stride=1, padding=0),
                )
                for _ in range(n_masks)
            ]
        )

    def forward(self, x: torch.Tensor, target_size: tuple[int, int]) -> torch.Tensor:
        feat = self.output_conv1(x)
        feat = self.upsample_2x(feat)
        feat = F.interpolate(feat, size=target_size, mode="bilinear", align_corners=False, antialias=False)
        return torch.cat([head(feat) for head in self.mask_heads], dim=1)


class DPTSegmentationHead(nn.Module):
    def __init__(
        self,
        nclass: int,
        in_channels: int,
        num_outputs: int = 3,
        features: int = 256,
        use_bn: bool = True,
        out_channels: Optional[list[int]] = None,
        use_clstoken: bool = False,
        patch_size: int = 16,
    ):
        super().__init__()
        out_channels = out_channels or [256, 512, 1024, 1024]
        self.nclass = nclass
        self.patch_size = patch_size
        self.use_clstoken = use_clstoken
        self.projects = nn.ModuleList(
            [nn.Conv2d(in_channels, c, kernel_size=1, stride=1, padding=0) for c in out_channels]
        )
        self.resize_layers = nn.ModuleList(
            [
                nn.ConvTranspose2d(out_channels[0], out_channels[0], kernel_size=4, stride=4, padding=0),
                nn.ConvTranspose2d(out_channels[1], out_channels[1], kernel_size=2, stride=2, padding=0),
                nn.Identity(),
                nn.Conv2d(out_channels[3], out_channels[3], kernel_size=3, stride=2, padding=1),
            ]
        )
        self.readout_projects = (
            nn.ModuleList([nn.Sequential(nn.Linear(2 * in_channels, in_channels), nn.GELU()) for _ in range(4)])
            if use_clstoken
            else None
        )
        self.scratch = _make_scratch(out_channels, features, groups=1, expand=False)
        self.scratch.refinenet1 = _make_fusion_block(features, use_bn)
        self.scratch.refinenet2 = _make_fusion_block(features, use_bn)
        self.scratch.refinenet3 = _make_fusion_block(features, use_bn)
        self.scratch.refinenet4 = _make_fusion_block(features, use_bn)
        self.mask_head = MultiMaskHead(features, num_outputs, inter_features=32)
        self.classifier_head = nn.Sequential(
            nn.AdaptiveAvgPool2d(1),
            nn.Flatten(),
            nn.Linear(features, 64),
            nn.ReLU(True),
            nn.Linear(64, num_outputs),
        )

    def forward(self, out_features: list[tuple[torch.Tensor, ...]], patch_h: int, patch_w: int):
        processed = []
        for i, feature_tuple in enumerate(out_features):
            if self.use_clstoken:
                patch_tokens, cls_token = feature_tuple[0], feature_tuple[1]
                readout = cls_token.unsqueeze(1).expand_as(patch_tokens)
                x = self.readout_projects[i](torch.cat((patch_tokens, readout), -1))
            else:
                x = feature_tuple[0]
            x = x.permute(0, 2, 1).reshape(x.shape[0], x.shape[-1], patch_h, patch_w)
            x = self.projects[i](x)
            x = self.resize_layers[i](x)
            processed.append(x)
        l1 = self.scratch.layer1_rn(processed[0])
        l2 = self.scratch.layer2_rn(processed[1])
        l3 = self.scratch.layer3_rn(processed[2])
        l4 = self.scratch.layer4_rn(processed[3])
        p4 = self.scratch.refinenet4(l4, size=l3.shape[2:])
        p3 = self.scratch.refinenet3(p4, l3, size=l2.shape[2:])
        p2 = self.scratch.refinenet2(p3, l2, size=l1.shape[2:])
        p1 = self.scratch.refinenet1(p2, l1)
        aux_out = self.classifier_head(p1)
        pred_masks = self.mask_head(p1, (int(patch_h * self.patch_size), int(patch_w * self.patch_size)))
        return pred_masks, aux_out


class DPTSegmentation(nn.Module):
    def __init__(self, num_outputs: int = 3):
        super().__init__()
        self.patch_size = 16
        encoder_config = DINOv3ViTConfig(
            patch_size=16,
            hidden_size=768,
            intermediate_size=3072,
            num_hidden_layers=12,
            num_attention_heads=12,
            hidden_act="gelu",
            attention_dropout=0.0,
            initializer_range=0.02,
            layer_norm_eps=1e-5,
            rope_theta=100.0,
            image_size=224,
            num_channels=3,
            query_bias=True,
            key_bias=False,
            value_bias=True,
            proj_bias=True,
            mlp_bias=True,
            layerscale_value=1.0,
            drop_path_rate=0.0,
            use_gated_mlp=False,
            num_register_tokens=4,
            pos_embed_shift=None,
            pos_embed_jitter=None,
            pos_embed_rescale=2.0,
        )
        self.encoder = DINOv3ViTModel(encoder_config)
        self.intermediate_layer_idx = (2, 5, 8, 11)
        self.n_register_tokens = getattr(self.encoder.config, "num_register_tokens", 4)
        self.seg_head = DPTSegmentationHead(
            nclass=1,
            num_outputs=num_outputs,
            in_channels=self.encoder.config.hidden_size,
            features=256,
            use_bn=True,
            out_channels=[256, 512, 1024, 1024],
            use_clstoken=False,
            patch_size=self.patch_size,
        )

    def forward(self, x: torch.Tensor):
        h, w = x.shape[-2:]
        outputs = self.encoder(pixel_values=x, output_hidden_states=True, return_dict=True)
        hidden_states = outputs.hidden_states
        features = [
            (hidden_states[idx][:, 1 + self.n_register_tokens :],)
            for idx in self.intermediate_layer_idx
        ]
        return self.seg_head(features, h // self.patch_size, w // self.patch_size)


def load_ben3_model(checkpoint_path: str, dtype: torch.dtype) -> DPTSegmentation:
    """Load `ben3.pth` safely onto CPU with transformers 4.x/5.x key remapping."""
    model = DPTSegmentation()
    state_dict = torch.load(checkpoint_path, map_location="cpu", weights_only=True)
    remapped = remap_state_dict(state_dict, model.state_dict().keys())
    model.load_state_dict(remapped, strict=True)
    return model.to(dtype=dtype).eval().requires_grad_(False)


def preprocess_batch(images_hwc: torch.Tensor, image_size: int = IMAGE_SIZE) -> torch.Tensor:
    """Convert ComfyUI `[B, H, W, C]` float `[0, 1]` images to `[B, 3, S, S]` float32 `[0, 1]` via LANCZOS4."""
    rgb_u8 = (
        images_hwc[..., :3]
        .detach()
        .clamp(0.0, 1.0)
        .mul(255.0)
        .round()
        .to(torch.uint8)
        .cpu()
        .numpy()
    )
    resized = [
        cv2.resize(frame, (image_size, image_size), interpolation=cv2.INTER_LANCZOS4)
        for frame in rgb_u8
    ]
    return torch.from_numpy(np.stack(resized, axis=0)).permute(0, 3, 1, 2).contiguous().float().div_(255.0)


@torch.inference_mode()
def predict_masks(
    model: DPTSegmentation,
    images_hwc: torch.Tensor,
    device: torch.device,
    use_fp16: bool = True,
    batch_size: int = 4,
    image_size: int = IMAGE_SIZE,
    on_progress: Optional[Callable[[int], None]] = None,
) -> torch.Tensor:
    """Predict `[B, H, W]` float32 foreground alpha masks in `[0, 1]` for a ComfyUI image batch."""
    from compat import batch_slices

    total, out_h, out_w = images_hwc.shape[0], images_hwc.shape[1], images_hwc.shape[2]
    mean = torch.tensor(IMAGENET_MEAN, dtype=torch.float32, device=device).view(1, 3, 1, 1)
    std = torch.tensor(IMAGENET_STD, dtype=torch.float32, device=device).view(1, 3, 1, 1)
    autocast = (
        torch.autocast(device_type="cuda", dtype=torch.float16)
        if use_fp16 and device.type == "cuda"
        else nullcontext()
    )

    out_masks = []
    for start, end in batch_slices(total, batch_size):
        chunk = preprocess_batch(images_hwc[start:end], image_size=image_size).to(
            device=device, dtype=torch.float32, non_blocking=True
        )
        normalized = (chunk - mean) / std
        with autocast:
            pred_masks, aux_out = model(normalized)
            pred_masks = torch.sigmoid(pred_masks)
            best_idx = aux_out.argmax(dim=1)
            batch_idx = torch.arange(pred_masks.shape[0], device=pred_masks.device)
            best = pred_masks[batch_idx, best_idx].unsqueeze(1)
        resized = (
            F.interpolate(best.float(), size=(out_h, out_w), mode="bilinear", align_corners=False)[:, 0]
            .clamp_(0.0, 1.0)
            .cpu()
        )
        out_masks.append(resized)
        if on_progress is not None:
            on_progress(end - start)
    return torch.cat(out_masks, dim=0)


def compose_foreground(
    images_hwc: torch.Tensor,
    masks_hw: torch.Tensor,
    background: str = "transparent",
) -> torch.Tensor:
    """Apply `[B, H, W]` mask to `[B, H, W, C]` images as RGBA (`transparent`) or solid RGB."""
    rgb = images_hwc[..., :3].detach().cpu().float().clamp(0.0, 1.0)
    alpha = masks_hw.detach().cpu().float().clamp(0.0, 1.0).unsqueeze(-1)
    if background == "transparent":
        return torch.cat([rgb, alpha], dim=-1)
    if background not in BACKGROUND_RGB:
        raise ValueError(f"unsupported background: {background}")
    bg = torch.tensor(BACKGROUND_RGB[background], dtype=torch.float32).view(1, 1, 1, 3)
    return (rgb * alpha + bg * (1.0 - alpha)).clamp_(0.0, 1.0)
