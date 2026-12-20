# RustJX application

From the project directory, start the server:

```sh
cargo run
```

Open [http://localhost:3000](http://localhost:3000).

Edit `app/page.tsx` to change the home page. Stop the server with Ctrl+C, then
rebuild and serve the app:

```sh
cargo rustjx dev
```

## Check TypeScript

From the generated application directory, install the local TypeScript compiler
and check your TSX changes:

```sh
npm install --save-dev typescript
cargo rustjx check
```

The check uses the application's `tsconfig.json` and reports type errors
without emitting JavaScript.

[Read the RustJX documentation](https://github.com/RustJX/rustjx#readme).
