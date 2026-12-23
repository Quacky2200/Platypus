// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// A script mod: compiled by the game at start in a sandbox (no Steam, editor, mod list or network),
// its component joins the game's. It makes a gold cube beside the hero and turns it.

class Spinner extends Component {
  private cube: GameObject | null = null;

  override onStart() {
    const cube = GameObject.createPrimitive("cube", { position: new Vector3(2.2, 0.6, 0), scale: new Vector3(0.6, 0.6, 0.6) });
    cube.getComponent(MeshRenderer)!.material = new Material(Color.hex("#e9c46a"), Color.black, 0.6);
    this.cube = cube;
  }

  override onUpdate(dt: number) {
    const cube = this.cube;
    if (!cube) return;
    cube.transform.rotation = cube.transform.rotation.mul(Quaternion.euler(0, 90 * dt, 20 * dt));
  }
}

register(Spinner);
