$ErrorActionPreference = 'Stop'
$outDir = Join-Path $PSScriptRoot ''
if (-not (Test-Path $outDir)) { New-Item -ItemType Directory -Path $outDir | Out-Null }
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..')).Path
$bodySrc = Join-Path $root 'assets\characters\face_probe_out\rust_full_character.png'
$faceDir = Join-Path $root 'assets\characters\face_probe_out'

$code = @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;

public static class PartBuilder
{
    const int W = 640, H = 640;

    static int[] Load(string path, out int w, out int h)
    {
        using (var bmp = new Bitmap(path))
        {
            w = bmp.Width; h = bmp.Height;
            var data = bmp.LockBits(new Rectangle(0, 0, w, h), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
            var arr = new int[w * h];
            Marshal.Copy(data.Scan0, arr, 0, arr.Length);
            bmp.UnlockBits(data);
            return arr;
        }
    }

    static void Save(string path, int[] arr, int w, int h)
    {
        using (var bmp = new Bitmap(w, h, PixelFormat.Format32bppArgb))
        {
            var data = bmp.LockBits(new Rectangle(0, 0, w, h), ImageLockMode.WriteOnly, PixelFormat.Format32bppArgb);
            Marshal.Copy(arr, 0, data.Scan0, arr.Length);
            bmp.UnlockBits(data);
            bmp.Save(path, ImageFormat.Png);
        }
    }

    static bool IsBg(int c)
    {
        int r = (c >> 16) & 255, g = (c >> 8) & 255, b = c & 255;
        return Math.Abs(r - 19) + Math.Abs(g - 22) + Math.Abs(b - 27) <= 26;
    }

    // Only keep skin-like pixels on the upper leg zone so skirt/lace pixels never travel with the leg.
    static bool SkinLike(int c)
    {
        int r = (c >> 16) & 255, g = (c >> 8) & 255, b = c & 255;
        return r > g && g >= b - 2 && (r - b) > 12 && r > 105;
    }

    static bool InRect(double x, double y, double x0, double y0, double x1, double y1)
    {
        return x >= x0 && x < x1 && y >= y0 && y < y1;
    }

    static bool InCircle(double x, double y, double cx, double cy, double r)
    {
        double dx = x - cx, dy = y - cy;
        return dx * dx + dy * dy <= r * r;
    }

    static bool InPoly(double x, double y, double[] p)
    {
        bool inside = false;
        int n = p.Length / 2;
        for (int i = 0, j = n - 1; i < n; j = i++)
        {
            double xi = p[i * 2], yi = p[i * 2 + 1], xj = p[j * 2], yj = p[j * 2 + 1];
            if (((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi) + xi)) inside = !inside;
        }
        return inside;
    }

    // Screen-left leg (character right): tighter above ankle, wider around the boot.
    static readonly double[] LegL = { 270,296, 314,296, 314,512, 305,512, 305,642, 254,642, 254,512, 270,512 };
    static readonly double[] LegR = { 324,296, 368,296, 368,512, 384,512, 384,642, 336,642, 336,512, 324,512 };

    public static void BuildBody(string srcPath, string outDir)
    {
        int w, h;
        int[] src = Load(srcPath, out w, out h);
        string[] names = { "thigh_l","thigh_r","shin_l","shin_r","foot_l","foot_r","mid","upper","arm_upper_l","arm_upper_r","arm_fore_l","arm_fore_r","head" };
        foreach (var name in names)
        {
            int[] dst = new int[W * H];
            for (int y = 0; y < H; y++)
            {
                double cy = y + 0.5;
                for (int x = 0; x < W; x++)
                {
                    double cx = x + 0.5;
                    bool headDisk = InCircle(cx, cy, 320, 86, 76);
                    bool armZoneL = InRect(cx, cy, 134, 116, 252, 186);
                    bool armZoneR = InRect(cx, cy, 388, 116, 506, 186);
                    bool capL = InCircle(cx, cy, 264, 150, 14);
                    bool capR = InCircle(cx, cy, 376, 150, 14);
                    bool legL = InPoly(cx, cy, LegL);
                    bool legR = InPoly(cx, cy, LegR);
                    bool kneeL = InCircle(cx, cy, 289, 418, 26) || cy > 418;
                    bool kneeR = InCircle(cx, cy, 348, 418, 26) || cy > 418;
                    bool footL = InCircle(cx, cy, 284, 512, 22) || cy > 512;
                    bool footR = InCircle(cx, cy, 356, 512, 22) || cy > 512;
                    int c = src[y * W + x];
                    bool upperLegOk = cy >= 344 || SkinLike(c);
                    bool inMask = false;
                    switch (name)
                    {
                        case "thigh_l": inMask = legL && !kneeL && upperLegOk; break;
                        case "shin_l": inMask = legL && kneeL && !footL && (cy < 344 || SkinLike(c)); break;
                        case "foot_l": inMask = legL && footL; break;
                        case "thigh_r": inMask = legR && !kneeR && upperLegOk; break;
                        case "shin_r": inMask = legR && kneeR && !footR && (cy < 344 || SkinLike(c)); break;
                        case "foot_r": inMask = legR && footR; break;
                        case "mid":
                            inMask = InRect(cx, cy, 188, 156, 452, 456) && !headDisk
                                && !(armZoneL && !capL) && !(armZoneR && !capR)
                                && !(cy >= 332 && (legL || legR));
                            break;
                        case "upper":
                            inMask = InRect(cx, cy, 120, 0, 520, 262) && (cy <= 220 || InCircle(cx, cy, 320, 214, 40))
                                && !headDisk
                                && !(armZoneL && !capL) && !(armZoneR && !capR);
                            break;
                        case "arm_upper_l":
                            inMask = (InRect(cx, cy, 222, 118, 260, 186) || InCircle(cx, cy, 264, 150, 28)) && !headDisk;
                            break;
                        case "arm_fore_l":
                            inMask = (InRect(cx, cy, 136, 138, 208, 174) || InCircle(cx, cy, 206, 155, 22)) && !headDisk;
                            break;
                        case "arm_upper_r":
                            inMask = (InRect(cx, cy, 380, 118, 418, 186) || InCircle(cx, cy, 376, 150, 28)) && !headDisk;
                            break;
                        case "arm_fore_r":
                            inMask = (InRect(cx, cy, 432, 138, 504, 174) || InCircle(cx, cy, 434, 155, 22)) && !headDisk;
                            break;
                        case "head": inMask = headDisk; break;
                    }
                    if (inMask && !IsBg(c)) dst[y * W + x] = c;
                }
            }
            Save(Path.Combine(outDir, "body_" + name + ".png"), dst, W, H);
        }
    }

    // Delta patch: keep only pixels that differ from the base frame; alpha fades with color distance.
    static int DeltaPixel(int pose, int baseC)
    {
        int pr = (pose >> 16) & 255, pg = (pose >> 8) & 255, pb = pose & 255;
        int br = (baseC >> 16) & 255, bg = (baseC >> 8) & 255, bb = baseC & 255;
        int d = Math.Abs(pr - br) + Math.Abs(pg - bg) + Math.Abs(pb - bb);
        double a = (d - 5.0) / 16.0;
        if (a < 0) a = 0; if (a > 1) a = 1;
        int alpha = (int)Math.Round(a * 255.0);
        return (pose & 0x00FFFFFF) | (alpha << 24);
    }

    static void DeltaPatch(int[] baseImg, int sw, int[] poseImg, int x0, int y0, int w, int h, string outPath)
    {
        int[] dst = new int[w * h];
        for (int y = 0; y < h; y++)
            for (int x = 0; x < w; x++)
            {
                int sx = x0 + x, sy = y0 + y;
                if (sx >= 0 && sy >= 0 && sx < sw && sy < sw)
                    dst[y * w + x] = DeltaPixel(poseImg[sy * sw + sx], baseImg[sy * sw + sx]);
            }
        Save(outPath, dst, w, h);
    }

    static void DeltaPatchMirrored(int[] baseImg, int sw, int[] poseImg, int destX0, int y0, int w, int h, string outPath)
    {
        // Mirrored destination rect [destX0, destX0+w): source column sx = 1012 - x.
        int[] dst = new int[w * h];
        for (int y = 0; y < h; y++)
            for (int x = 0; x < w; x++)
            {
                int dx = destX0 + x;
                int sx = 1012 - dx, sy = y0 + y;
                if (sx >= 0 && sy >= 0 && sx < sw && sy < sw)
                    dst[y * w + x] = DeltaPixel(poseImg[sy * sw + sx], baseImg[sy * sw + sx]);
            }
        Save(outPath, dst, w, h);
    }

    public static void BuildFace(string faceDir, string outDir)
    {
        File.Copy(Path.Combine(faceDir, "rust_face_front.png"), Path.Combine(outDir, "face_base.png"), true);
        int fw, fh, bw, bh;
        int[] baseImg = Load(Path.Combine(faceDir, "rust_face_front.png"), out bw, out bh);
        int[] jaw = Load(Path.Combine(faceDir, "face_pose", "jaw_open.png"), out fw, out fh);
        DeltaPatch(baseImg, bw, jaw, 320, 840, 390, 184, Path.Combine(outDir, "face_patch_jaw.png"));
        int[] blinkL = Load(Path.Combine(faceDir, "face_pose", "blink_l.png"), out fw, out fh);
        DeltaPatch(baseImg, bw, blinkL, 570, 540, 330, 220, Path.Combine(outDir, "face_patch_blink_l.png"));
        int[] blinkR = Load(Path.Combine(faceDir, "face_pose", "blink_r.png"), out fw, out fh);
        DeltaPatch(baseImg, bw, blinkR, 124, 540, 330, 220, Path.Combine(outDir, "face_patch_blink_r.png"));
        int[] browUp = Load(Path.Combine(faceDir, "face_pose", "brow_up.png"), out fw, out fh);
        DeltaPatch(baseImg, bw, browUp, 560, 350, 344, 210, Path.Combine(outDir, "face_patch_brow_l_up.png"));
        DeltaPatchMirrored(baseImg, bw, browUp, 120, 350, 344, 210, Path.Combine(outDir, "face_patch_brow_r_up.png"));
        int[] browDown = Load(Path.Combine(faceDir, "face_pose", "brow_down.png"), out fw, out fh);
        DeltaPatch(baseImg, bw, browDown, 560, 350, 344, 210, Path.Combine(outDir, "face_patch_brow_l_down.png"));
        DeltaPatchMirrored(baseImg, bw, browDown, 120, 350, 344, 210, Path.Combine(outDir, "face_patch_brow_r_down.png"));
    }
}
'@

Add-Type -TypeDefinition $code -ReferencedAssemblies System.Drawing
[PartBuilder]::BuildBody($bodySrc, $outDir)
[PartBuilder]::BuildFace($faceDir, $outDir)
Get-ChildItem $outDir -Filter *.png | Sort-Object Name | ForEach-Object { "{0,-32} {1,6} KB" -f $_.Name, [math]::Round($_.Length/1KB) }
