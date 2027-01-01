"""Makes the image files of the tests with Pillow (python3 make.py, in this
folder). They are small drawings of this script, with made-up metadata."""

from PIL import ExifTags, Image, ImageCms, ImageDraw, PngImagePlugin
from PIL.TiffImagePlugin import IFDRational


def drawing(mode="RGBA", size=(12, 9)):
    image = Image.new("RGBA", size)
    for y in range(size[1]):
        for x in range(size[0]):
            image.putpixel((x, y), (x * 20, y * 25, 200 - x * y, 255 if x > 2 else x * 80))
    return image.convert(mode)


def metadata():
    exif = Image.Exif()
    exif[ExifTags.Base.Make] = "Example Cameras"
    exif[ExifTags.Base.Model] = "One"
    exif[ExifTags.Base.Orientation] = 6
    exif[ExifTags.Base.Artist] = "Alex Example"
    exif[ExifTags.Base.XResolution] = 72.0
    shot = exif.get_ifd(ExifTags.IFD.Exif)
    shot[ExifTags.Base.ExposureTime] = IFDRational(1, 250)
    shot[ExifTags.Base.FNumber] = IFDRational(28, 10)
    shot[ExifTags.Base.ISOSpeedRatings] = 200
    shot[ExifTags.Base.DateTimeOriginal] = "2026:05:04 10:20:30"
    shot[ExifTags.Base.BodySerialNumber] = "SN-12345"
    place = exif.get_ifd(ExifTags.IFD.GPSInfo)
    place[ExifTags.GPS.GPSLatitudeRef] = "N"
    place[ExifTags.GPS.GPSLatitude] = (51.0, 30.0, 0.0)
    place[ExifTags.GPS.GPSLongitudeRef] = "W"
    place[ExifTags.GPS.GPSLongitude] = (0.0, 7.0, 30.0)
    return exif.tobytes()


icc = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
xmp = b"<x:xmpmeta xmlns:x='adobe:ns:meta/'><city>Exampletown</city></x:xmpmeta>"

drawing("RGB").save("photo.jpg", exif=metadata(), icc_profile=icc, xmp=xmp, dpi=(72, 72), comment=b"A comment")
drawing("L").save("grey-progressive.jpg", progressive=True)
frames = [drawing("RGBA"), drawing("RGBA").rotate(180), drawing("RGBA").rotate(90)]
frames[0].save("three.gif", save_all=True, append_images=frames[1:], duration=[100, 200, 50], loop=0)
frames[0].save("three.webp", save_all=True, append_images=frames[1:], duration=[100, 200, 50], loop=2, lossless=True)
drawing("RGB").save("lossy.webp", quality=50)
drawing("RGBA").save("lossless.webp", lossless=True, exif=metadata(), icc_profile=icc, xmp=xmp)
frames[0].save("three.png", save_all=True, append_images=frames[1:], duration=[100, 200, 50], loop=3)
texts = PngImagePlugin.PngInfo()
texts.add_text("Title", "Caf\u00e9")
texts.add_text("Notes", "packed " * 20, zip=True)
texts.add_itxt("Beschreibung", "Gr\u00fc\u00dfe", "de", "Beschreibung")
texts.add_itxt("XML:com.adobe.xmp", xmp.decode())
drawing().save("texts.png", pnginfo=texts, exif=metadata(), icc_profile=icc, dpi=(144, 144))
drawing(size=(48, 48)).save("sizes.ico", sizes=[(16, 16), (32, 32), (48, 48)], bitmap_format="bmp")
drawing(size=(48, 48)).save("packed.ico", sizes=[(16, 16), (48, 48)])
drawing("RGB").save("colours.bmp")
drawing("RGB").quantize(16).save("palette.bmp")


def badge(colour, steam):
    """A cup on a round ground, drawn large and made smaller for soft edges."""
    image = Image.new("RGBA", (1280, 1280))
    draw = ImageDraw.Draw(image)
    draw.ellipse((40, 40, 1240, 1240), fill=colour)
    draw.ellipse((820, 560, 1080, 840), outline="white", width=56)
    draw.rounded_rectangle((320, 480, 920, 960), 130, fill="white")
    draw.rectangle((320, 480, 920, 640), fill="white")
    draw.rounded_rectangle((280, 1000, 960, 1050), 25, fill=(255, 255, 255, 150))
    for x in steam:
        draw.arc((x, 220, x + 120, 340), 90, 270, fill="white", width=30)
        draw.arc((x, 310, x + 120, 430), 270, 90, fill="white", width=30)
    return image.resize((256, 256), Image.Resampling.LANCZOS)


made = PngImagePlugin.PngInfo()
made.add_text("Title", "Shop badge")
made.add_text("Software", "Example Draw 2.1")
badge((36, 99, 160), [460, 640]).save("badge.png", pnginfo=made, exif=metadata(), icc_profile=icc, dpi=(144, 144), optimize=True)
badge((36, 99, 160), [460, 550, 640]).quantize(64).save("badge-small.png", optimize=True)
