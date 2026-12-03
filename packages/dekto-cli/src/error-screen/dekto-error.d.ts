/** The module the CLI makes for each failure. */
declare module "dekto:error" {
  const data: import("./data.js").ScreenData;
  export default data;
}
