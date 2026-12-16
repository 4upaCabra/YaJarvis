import os
import subprocess
import sys
args = [arg for arg in sys.argv[1:] if arg not in ("-Wl,--fix-cortex-a53-843419", "-lgcc_s","-nodefaultlibs")]
sys.exit(subprocess.call([os.environ.get("ZIG","zig"),"cc","-target","arm-linux-gnueabihf.2.30","-mcpu=cortex_a7",*args,"-lunwind"]))
