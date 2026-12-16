import subprocess, time
p = subprocess.Popen([r"C:\Program Files\Zime\zime-server.exe"], cwd=r"C:\Program Files\Zime",
                     creationflags=0x8|0x200, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
time.sleep(1.2)
print("pid", p.pid)
