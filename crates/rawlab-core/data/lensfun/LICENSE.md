# Lens profiles from lensfun

`lensfun.json` is converted from the lens database of the lensfun project
(<https://github.com/lensfun/lensfun>, `data/db`, commit `f6becae`), by
`tools/lensfun/convert.py`. The conversion keeps only the calibration data rawlab can apply
(rectilinear lenses; ptlens, poly3 and poly5 distortion; linear and poly3 TCA; pa vignetting)
and changes the file format. It does not change any calibration value.

The lensfun database is © the lensfun contributors and is licensed under the Creative Commons
Attribution-ShareAlike 3.0 Unported license (CC BY-SA 3.0), full text in `CC-BY-SA-3.0.txt`.
`lensfun.json`, as an adaptation of it, is distributed under the same license. This license
covers only the files in this folder; the rest of rawlab is MIT licensed.

To update: clone lensfun, then run
`python3 -I tools/lensfun/convert.py <lensfun>/data/db <commit> > crates/rawlab-core/data/lensfun/lensfun.json`
and update the commit above.
