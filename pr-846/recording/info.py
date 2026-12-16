import sys
from PIL import Image
im=Image.open(sys.argv[1]); print(im.size, im.info.get('loop'), getattr(im,'n_frames',1))
d=[]; 
for i in range(im.n_frames):
    im.seek(i); d.append(im.info.get('duration'))
print('total ms',sum(d), 'durations', d[:10], '...', d[-5:])
