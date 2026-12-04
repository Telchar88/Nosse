# Modele rozpoznawania twarzy

Nosse Foto używa dwóch modeli ONNX z projektu OpenCV Zoo (https://github.com/opencv/opencv_zoo):

| Plik | Zadanie | W repozytorium | SHA-256 |
|---|---|---|---|
| `yunet_2023mar.onnx` | wykrywanie twarzy (YuNet) | tak (233 KB) | `8F2383E4DD3CFBB4553EA8718107FC0423210DC964F9F4280604804ED2552FA4` |
| `sface_2021dec.onnx` | odciski twarzy (SFace) | **nie** (38 MB) — pobierz z OpenCV Zoo, katalog `models/face_recognition_sface` | `0BA9FBFA01B5270C96627C4EF784DA859931E02F04419C829E83484087C34E79` |

Program szuka modeli w katalogu `models` obok pliku wykonywalnego, w katalogu `models` projektu albo w katalogu
z zmiennej środowiskowej `NOSSE_MODELS`. Wydania (instalator) zawierają oba modele.

> **Do zweryfikowania przed publikacją repozytorium:** licencje obu modeli (według informacji projektu OpenCV Zoo: YuNet — MIT,
> SFace — Apache-2.0) i warunki ich redystrybucji.