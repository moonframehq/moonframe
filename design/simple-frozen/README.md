# Mockups: freezing a UI in Simple

`pictures.luau` draws the sample windows, `mockups.luau` the ideas with those
pictures in them. Draw the pictures first, with Simple's look:

```sh
D=/private/tmp/simple-frozen
mkdir -p $D/user && cp examples/simple/style.luau $D/user/
moonframe --user $D/user mockup render design/simple-frozen/pictures.luau --out $D/pictures
moonframe --user $D/user mockup page design/simple-frozen/mockups.luau --out $D/page
```

Then put the pictures in, as a headless render draws none from a file:

```sh
python3 design/simple-frozen/fill.py $D/pictures $D/page
```
