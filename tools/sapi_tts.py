# Minimal IDispatch client for SAPI TTS -> 16kHz 16-bit mono WAV (no external deps).
import ctypes
from ctypes import wintypes as wt

ole32 = ctypes.windll.ole32
oleaut32 = ctypes.windll.oleaut32

ole32.CoInitializeEx.argtypes = [ctypes.c_void_p, wt.DWORD]
ole32.CoInitializeEx.restype = ctypes.c_long
ole32.CLSIDFromProgID.argtypes = [wt.LPCWSTR, ctypes.c_void_p]
ole32.CLSIDFromProgID.restype = ctypes.c_long
ole32.CoCreateInstance.argtypes = [ctypes.c_void_p, ctypes.c_void_p, wt.DWORD, ctypes.c_void_p, ctypes.POINTER(ctypes.c_void_p)]
ole32.CoCreateInstance.restype = ctypes.c_long
oleaut32.SysAllocString.argtypes = [wt.LPCWSTR]
oleaut32.SysAllocString.restype = ctypes.c_void_p
oleaut32.SysFreeString.argtypes = [ctypes.c_void_p]
oleaut32.VariantClear.argtypes = [ctypes.c_void_p]
oleaut32.VariantClear.restype = ctypes.c_long


class GUID(ctypes.Structure):
    _fields_ = [("Data1", wt.DWORD), ("Data2", wt.WORD), ("Data3", wt.WORD), ("Data4", ctypes.c_ubyte * 8)]


class _VUNION(ctypes.Union):
    _fields_ = [
        ("llVal", ctypes.c_longlong),
        ("lVal", ctypes.c_long),
        ("boolVal", ctypes.c_short),
        ("bstrVal", ctypes.c_void_p),
        ("pdispVal", ctypes.c_void_p),
        ("uiVal", ctypes.c_ulong),
        ("pad", ctypes.c_ubyte * 16),
    ]


class VARIANT(ctypes.Structure):
    _fields_ = [
        ("vt", ctypes.c_ushort),
        ("r1", ctypes.c_ushort),
        ("r2", ctypes.c_ushort),
        ("r3", ctypes.c_ushort),
        ("v", _VUNION),
    ]


class DISPPARAMS(ctypes.Structure):
    _fields_ = [
        ("rgvarg", ctypes.POINTER(VARIANT)),
        ("rgdispidNamedArgs", ctypes.c_void_p),
        ("cArgs", wt.UINT),
        ("cNamedArgs", wt.UINT),
    ]


VT_EMPTY = 0
VT_I4 = 3
VT_BSTR = 8
VT_DISPATCH = 9
VT_BOOL = 11

DISPATCH_METHOD = 1
DISPATCH_PROPERTYGET = 2
DISPATCH_PROPERTYPUT = 4
DISPATCH_PROPERTYPUTREF = 8
DISPID_PROPERTYPUT = -3
IID_NULL = ctypes.pointer(GUID(0, 0, 0, (ctypes.c_ubyte * 8)()))
IID_IDispatch = GUID(0x00020400, 0, 0, (ctypes.c_ubyte * 8)(0xC0, 0, 0, 0, 0, 0, 0, 0x46))


class ComObj:
    def __init__(self, pdisp):
        self.p = pdisp

    def _vtbl(self):
        pp = ctypes.cast(self.p, ctypes.POINTER(ctypes.POINTER(ctypes.c_void_p)))
        return pp.contents

    def release(self):
        if self.p:
            fn = ctypes.WINFUNCTYPE(wt.ULONG, ctypes.c_void_p)(self._vtbl()[2])
            fn(self.p)
            self.p = None

    def _getid(self, name):
        vt = self._vtbl()
        fn = ctypes.WINFUNCTYPE(ctypes.c_long, ctypes.c_void_p, ctypes.c_void_p, ctypes.POINTER(wt.LPCWSTR), wt.UINT, wt.DWORD, ctypes.POINTER(ctypes.c_long))(vt[5])
        names = (wt.LPCWSTR * 1)(name)
        dispid = ctypes.c_long(0)
        hr = fn(self.p, ctypes.byref(IID_NULL), names, 1, 0, ctypes.byref(dispid))
        if hr != 0:
            raise OSError("GetIDsOfNames(%s) hr=0x%08X" % (name, hr & 0xFFFFFFFF))
        return dispid.value

    def call(self, name, flags, args=()):
        """args: list of (kind, value) in normal order; kind in 'bstr','i4','bool','disp'."""
        dispid = self._getid(name)
        n = len(args)
        arr = (VARIANT * max(n, 1))()
        hold = []
        for i, (kind, val) in enumerate(args):
            slot = arr[n - 1 - i]
            slot.vt = 0
            if kind == "bstr":
                ptr = oleaut32.SysAllocString(val)
                hold.append(ptr)
                slot.vt = VT_BSTR
                slot.v.bstrVal = ptr
            elif kind == "i4":
                slot.vt = VT_I4
                slot.v.lVal = int(val)
            elif kind == "bool":
                slot.vt = VT_BOOL
                slot.v.boolVal = -1 if val else 0
            elif kind == "disp":
                slot.vt = VT_DISPATCH
                slot.v.pdispVal = val.p if isinstance(val, ComObj) else val
            else:
                raise ValueError(kind)
        dp = DISPPARAMS()
        dp.rgvarg = arr
        dp.cArgs = n
        named = None
        if flags & (DISPATCH_PROPERTYPUT | DISPATCH_PROPERTYPUTREF):
            named = ctypes.c_long(DISPID_PROPERTYPUT)
            dp.rgdispidNamedArgs = ctypes.cast(ctypes.byref(named), ctypes.c_void_p)
            dp.cNamedArgs = 1
        else:
            dp.rgdispidNamedArgs = None
            dp.cNamedArgs = 0
        res = VARIANT()
        res.vt = 0
        vt = self._vtbl()
        fn = ctypes.WINFUNCTYPE(ctypes.c_long, ctypes.c_void_p, ctypes.c_long, ctypes.c_void_p, wt.DWORD, wt.WORD, ctypes.POINTER(DISPPARAMS), ctypes.POINTER(VARIANT), ctypes.c_void_p, ctypes.c_void_p)(vt[6])
        hr = fn(self.p, dispid, ctypes.byref(IID_NULL), 0, flags, ctypes.byref(dp), ctypes.byref(res), None, None)
        for ptr in hold:
            pass
        if hr != 0:
            raise OSError("Invoke(%s) hr=0x%08X" % (name, hr & 0xFFFFFFFF))
        out = None
        if res.vt == VT_DISPATCH and res.v.pdispVal:
            out = ComObj(res.v.pdispVal)
        elif res.vt == VT_BSTR and res.v.bstrVal:
            out = ctypes.wstring_at(res.v.bstrVal)
            oleaut32.SysFreeString(res.v.bstrVal)
        elif res.vt == VT_I4:
            out = res.v.lVal
        elif res.vt == VT_BOOL:
            out = res.v.boolVal
        for ptr in hold:
            oleaut32.SysFreeString(ptr)
        return out

    def get(self, name):
        return self.call(name, DISPATCH_PROPERTYGET)

    def put(self, name, kind, val, putref=False):
        return self.call(name, DISPATCH_PROPERTYPUTREF if putref else DISPATCH_PROPERTYPUT, [(kind, val)])

    def m(self, name, args=()):
        return self.call(name, DISPATCH_METHOD, args)


def create(progid):
    clsid = GUID()
    hr = ole32.CLSIDFromProgID(progid, ctypes.byref(clsid))
    if hr != 0:
        raise OSError("CLSIDFromProgID(%s) hr=0x%08X" % (progid, hr & 0xFFFFFFFF))
    p = ctypes.c_void_p()
    hr = ole32.CoCreateInstance(ctypes.byref(clsid), None, 1, ctypes.byref(IID_IDispatch), ctypes.byref(p))
    if hr != 0:
        raise OSError("CoCreateInstance(%s) hr=0x%08X" % (progid, hr & 0xFFFFFFFF))
    return ComObj(p.value)


def synth(text, out_wav, voice_name=None):
    ole32.CoInitializeEx(None, 0x2)
    voice = create("SAPI.SpVoice")
    stream = create("SAPI.SpFileStream")
    try:
        fmt_obj = stream.get("Format")
        fmt_obj.put("Type", "i4", 18)  # SAFT16kHz16BitMono
        stream.m("Open", [("bstr", out_wav), ("i4", 3), ("bool", False)])
        voice.put("AudioOutputStream", "disp", stream, putref=True)
        voice.m("Speak", [("bstr", text), ("i4", 0)])
        stream.m("Close")
    finally:
        stream.release()
        voice.release()


if __name__ == "__main__":
    import sys
    synth("今天天气不错，我们出去走走。", sys.argv[1] if len(sys.argv) > 1 else "target/tts_test.wav")
    print("ok")
