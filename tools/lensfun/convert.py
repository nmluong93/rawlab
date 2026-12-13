#!/usr/bin/env python3
"""Convert the lensfun database (XML) into the compact JSON rawlab bundles.

Usage: python3 -I tools/lensfun/convert.py <lensfun>/data/db <commit> > crates/rawlab-core/data/lensfun/lensfun.json

Keeps what rawlab can apply: rectilinear lenses with ptlens / poly3 / poly5 distortion,
linear / poly3 TCA and pa vignetting (one entry per focal length and aperture, the farthest
focus distance). The output is licensed CC BY-SA 3.0 like its source; see LICENSE.md next to it.
"""
import json
import os
import sys
import xml.etree.ElementTree as ET


def text(el, tag):
    """The untranslated text of the first `tag` child (no lang attribute), or None."""
    best = None
    for c in el.findall(tag):
        if c.get("lang") is None:
            return (c.text or "").strip()
        best = best or (c.text or "").strip()
    return best


def num(v, default=0.0):
    return float(v) if v is not None else default


def r(x):
    return float(f"{x:.6g}")


def aspect(v):
    if not v:
        return 1.5
    if ":" in v:
        a, b = v.split(":")
        return float(a) / float(b)
    return float(v)


def main(folder, commit):
    cameras, lenses = [], []
    for name in sorted(os.listdir(folder)):
        if not name.endswith(".xml"):
            continue
        root = ET.parse(os.path.join(folder, name)).getroot()
        for cam in root.findall("camera"):
            maker, model = text(cam, "maker"), text(cam, "model")
            crop = cam.findtext("cropfactor")
            if maker and model and crop:
                cameras.append([maker, model, cam.findtext("mount") or "", r(float(crop))])
        for lens in root.findall("lens"):
            kind = (lens.findtext("type") or "rectilinear").strip()
            cal = lens.find("calibration")
            maker, model = text(lens, "maker"), text(lens, "model")
            if kind != "rectilinear" or cal is None or not maker or not model:
                continue
            dist, tca, vig = [], [], {}
            for d in cal.findall("distortion"):
                m, f = d.get("model"), num(d.get("focal"))
                if m == "ptlens":
                    dist.append([r(f), "ptlens", r(num(d.get("a"))), r(num(d.get("b"))), r(num(d.get("c")))])
                elif m == "poly3":
                    dist.append([r(f), "poly3", r(num(d.get("k1"))), 0, 0])
                elif m == "poly5":
                    dist.append([r(f), "poly5", r(num(d.get("k1"))), r(num(d.get("k2"))), 0])
            for t in cal.findall("tca"):
                m, f = t.get("model"), num(t.get("focal"))
                if m == "linear":
                    tca.append([r(f), 0, 0, r(num(t.get("kr"), 1)), 0, 0, r(num(t.get("kb"), 1))])
                elif m == "poly3":
                    tca.append([r(f), r(num(t.get("br"))), r(num(t.get("cr"))), r(num(t.get("vr"), 1)),
                                r(num(t.get("bb"))), r(num(t.get("cb"))), r(num(t.get("vb"), 1))])
            for v in cal.findall("vignetting"):
                if v.get("model") != "pa":
                    continue
                key = (num(v.get("focal")), num(v.get("aperture")))
                d = num(v.get("distance"), 1000)
                if key not in vig or d > vig[key][0]:
                    vig[key] = (d, [r(key[0]), r(key[1]), r(num(v.get("k1"))), r(num(v.get("k2"))), r(num(v.get("k3")))])
            if not (dist or tca or vig):
                continue
            focal = lens.find("focal")
            focals = [e[0] for e in dist + tca] + [k[0] for k in vig]
            lenses.append({
                "maker": maker,
                "model": model,
                "mounts": [m.text.strip() for m in lens.findall("mount") if m.text],
                "crop": r(num(lens.findtext("cropfactor"), 1)),
                "aspect": r(aspect(lens.findtext("aspect-ratio"))),
                "focal": [r(num(focal.get("min") or focal.get("value"))), r(num(focal.get("max") or focal.get("value")))] if focal is not None else [min(focals), max(focals)],
                "dist": sorted(dist),
                "tca": sorted(tca),
                "vig": sorted(v[1] for v in vig.values()),
            })
    json.dump({"source": f"lensfun {commit}", "cameras": cameras, "lenses": lenses}, sys.stdout,
              separators=(",", ":"), ensure_ascii=False)


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
