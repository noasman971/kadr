import { connect } from "./phone.mjs";
const p = await connect(); console.log(JSON.stringify(await p.run(process.argv[2]), null, 1)); console.log(p.errors.join("\n")); p.close(); process.exit(0);
