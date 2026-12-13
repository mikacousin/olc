"""Unit tests for persistent 2D dimensions, stage axes, and callout annotations."""

from __future__ import annotations

import io
import json
from typing import Any

from olc.core.app import CoreApplication
from olc.dmx_engine.patch_snapshot import build_snapshot
from olc.files.olc.writer import OlcWriter
from olc.files.parsed_data import ParsedData
from olc.show.lightshow import ANNOTATION_KINDS, LightShow, PlanAnnotation


def _cmd(app: CoreApplication, payload: dict[str, Any]) -> dict[str, Any]:
    res = app._handle_viz_command(payload)  # pylint: disable=protected-access
    assert isinstance(res, dict)
    return res


def test_annotation_crud_and_snapshot_all_kinds() -> None:
    app = CoreApplication(settings=None)
    ls = app.lightshow

    # 1. Create a constrained linear dimension, a Center Line, and a Callout
    r_dim = _cmd(
        app,
        {
            "cmd": "annotation_add",
            "kind": "dim_linear",
            "points": [[-4.0, 0.0], [4.0, 0.0]],
            "offset": 0.8,
            "projection": "top",
        },
    )
    assert r_dim["ok"] is True
    dim_uid = str(r_dim["uid"])

    r_cl = _cmd(
        app,
        {
            "cmd": "annotation_add",
            "kind": "center_line",
            "points": [[0.0, -5.0], [0.0, 5.0]],
            "text": "CL",
            "projection": "top",
        },
    )
    assert r_cl["ok"] is True

    r_call = _cmd(
        app,
        {
            "cmd": "annotation_add",
            "kind": "callout",
            "points": [[2.0, 1.0], [3.5, 2.5]],
            "text": "Perche Face 2x16A",
            "projection": "top",
        },
    )
    assert r_call["ok"] is True
    assert len(ls.annotations) == 3

    # 2. Update dimension offset and text
    r_upd = _cmd(
        app,
        {
            "cmd": "annotation_update",
            "uid": dim_uid,
            "offset": -1.2,
            "text": "Ouverture 8.00 m",
            "commit": True,
        },
    )
    assert r_upd["ok"] is True
    assert ls.annotations[0].offset == -1.2
    assert ls.annotations[0].text == "Ouverture 8.00 m"

    # 3. Verify snapshot JSON contains all annotations
    snap = json.loads(
        build_snapshot(
            ls.patch.devices.values(),
            version=1,
            annotations=ls.annotations,
        ).decode("utf-8")
    )
    assert len(snap["annotations"]) == 3
    assert {a["kind"] for a in snap["annotations"]} == {
        "dim_linear",
        "center_line",
        "callout",
    }

    # 4. Delete annotation
    r_del = _cmd(app, {"cmd": "annotation_delete", "uid": dim_uid})
    assert r_del["ok"] is True
    assert len(ls.annotations) == 2


def test_annotations_olc_roundtrip_covers_all_12_vectorworks_kinds() -> None:
    app = CoreApplication(settings=None)
    ls = app.lightshow
    for idx, kind in enumerate(ANNOTATION_KINDS):
        pts = (
            [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0)]
            if kind == "dim_angular"
            else [
                (float(idx), 0.0),
                (float(idx) + 2.0, 1.0),
            ]
        )
        ls.annotations.append(
            PlanAnnotation(
                uid=f"ann_{idx}",
                kind=kind,
                points=pts,
                offset=0.75,
                diameter=(kind == "dim_radial"),
                elevation_z=6.5 if kind == "dim_elevation" else None,
                text=f"Label {kind}",
                projection="front" if kind == "dim_elevation" else "top",
            )
        )

    buf = io.BytesIO()
    writer = OlcWriter(None, ls)
    writer.stream = buf
    writer.export()

    payload = json.loads(buf.getvalue().decode("utf-8"))
    assert len(payload["annotations"]) == 12

    ls2 = LightShow()
    pd = ParsedData(ls2)
    pd.data["annotations"] = payload["annotations"]
    pd.import_annotations()
    assert len(ls2.annotations) == 12
    assert [a.kind for a in ls2.annotations] == list(ANNOTATION_KINDS)
    rad = next(a for a in ls2.annotations if a.kind == "dim_radial")
    assert rad.diameter is True
    elev = next(a for a in ls2.annotations if a.kind == "dim_elevation")
    assert elev.elevation_z == 6.5
    assert elev.projection == "front"
