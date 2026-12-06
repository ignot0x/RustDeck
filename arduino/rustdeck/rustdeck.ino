// RustDeck firmware – protocol-compatible with ConsoleDeck.
//
// Changes to the original sketch:
// * Buttons trigger once per press (falling edge + 25 ms debounce). The old
//   sketch re-sent the button every 500 ms while it was held down, and a quick
//   double press within 500 ms was swallowed.
// * The encoder push button is edge-triggered the same way.
// * The WHO handshake no longer blocks the loop for up to 1 s on partial input.
//
// Wiring (all buttons between pin and GND, INPUT_PULLUP):
//   Encoder CLK / DT / SW = 5 / 4 / 3
//   Buttons 1–7 = 6–12, Buttons 8–9 = A0 / A1, Media button = 2

#define CLK 5
#define DT 4
#define SW 3

const uint8_t buttonPins[] = {6, 7, 8, 9, 10, 11, 12, A0, A1, 2};  // last = MEDIA
const uint8_t BUTTONS = sizeof(buttonPins);
const unsigned long DEBOUNCE_MS = 25;

int counter = 0;
int lastStateCLK;

bool stableState[BUTTONS + 1];        // index BUTTONS = encoder switch
bool lastReading[BUTTONS + 1];
unsigned long lastChange[BUTTONS + 1];

String rx;

void setup() {
  Serial.begin(9600);
  pinMode(CLK, INPUT);
  pinMode(DT, INPUT);
  pinMode(SW, INPUT_PULLUP);
  lastStateCLK = digitalRead(CLK);
  for (uint8_t i = 0; i < BUTTONS; i++) pinMode(buttonPins[i], INPUT_PULLUP);
  for (uint8_t i = 0; i <= BUTTONS; i++) {
    stableState[i] = HIGH;
    lastReading[i] = HIGH;
    lastChange[i] = 0;
  }
}

void handleSerial() {
  while (Serial.available() > 0) {
    char c = Serial.read();
    if (c == '\n') {
      rx.trim();
      if (rx == "WHO") Serial.println("CONSOLEDECK");
      rx = "";
    } else if (rx.length() < 16) {
      rx += c;
    }
  }
}

// Returns true once when the input goes from released to pressed.
bool pressed(uint8_t index, uint8_t pin) {
  bool reading = digitalRead(pin);
  unsigned long now = millis();
  if (reading != lastReading[index]) {
    lastReading[index] = reading;
    lastChange[index] = now;
  }
  if (now - lastChange[index] >= DEBOUNCE_MS && reading != stableState[index]) {
    stableState[index] = reading;
    return reading == LOW;
  }
  return false;
}

void loop() {
  handleSerial();

  int currentStateCLK = digitalRead(CLK);
  if (currentStateCLK != lastStateCLK) {
    if (digitalRead(DT) != currentStateCLK) counter++;
    else counter--;
    Serial.print("VOLUME_");
    Serial.println(counter);
  }
  lastStateCLK = currentStateCLK;

  if (pressed(BUTTONS, SW)) Serial.println("MUTE");

  for (uint8_t i = 0; i < BUTTONS; i++) {
    if (pressed(i, buttonPins[i])) {
      if (i < BUTTONS - 1) {
        Serial.print("BUTTON_");
        Serial.println(i + 1);
      } else {
        Serial.println("MEDIA");
      }
    }
  }
}
