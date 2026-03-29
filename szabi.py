import serial
import struct
import time
import threading
import collections
import numpy as np
import matplotlib.pyplot as plt
import matplotlib.animation as animation

# --- CONFIGURATION ---
PORT = 'COM10'  # Update this to your port (e.g., '/dev/ttyACM0' on Linux)
BAUD = 115200
DISPLAY_WINDOW = 50  # Nagyon lecsökkentve, hogy jól látszódjanak a pontok
BYTES_PER_SAMPLE = 2

# We'll use a thread-safe deque for real-time plot updates
ch0_data = collections.deque([0.0] * DISPLAY_WINDOW, maxlen=DISPLAY_WINDOW)
ch1_data = collections.deque([0.0] * DISPLAY_WINDOW, maxlen=DISPLAY_WINDOW)

is_running = True

def serial_reader():
    try:
        with serial.Serial(PORT, BAUD, timeout=0.1) as ser:
            # 1. Send 'X' to stop any existing stream
            print("Stopping current stream...")
            ser.write(b'X')
            time.sleep(1)
            
            # 2. Flush the input buffer to clear stale data
            ser.reset_input_buffer()
            print("Buffer flushed. Starting new collection...")
            
            # 3. Send 'W' to start
            ser.write(b'W')
            
            raw_data = bytearray()
            bytes_per_set = BYTES_PER_SAMPLE * 2  # 1 sample from Ch0 + 1 from Ch1 = 4 bytes
            
            with open("test1.txt", "w") as f:
                while is_running:
                    chunk = ser.read(2048)
                    if chunk:
                        raw_data.extend(chunk)
                        
                        num_complete_sets = len(raw_data) // bytes_per_set
                        if num_complete_sets > 0:
                            bytes_to_process = num_complete_sets * bytes_per_set
                            fmt = f"<{num_complete_sets * 2}H"
                            samples = struct.unpack(fmt, raw_data[:bytes_to_process])
                            
                            raw_data = raw_data[bytes_to_process:]
                            
                            # RP2040 ADC is 12-bit (0-4095) across 3.3V
                            ch0_volts = [(n * 3.3) / 4095 for n in samples[0::2]]
                            ch1_volts = [(n * 3.3) / 4095 for n in samples[1::2]]
                            
                            ch0_data.extend(ch0_volts)
                            ch1_data.extend(ch1_volts)

                            f.write(f"{ch0_volts} {ch1_volts}\n")
                            f.flush()
            
            ser.write(b'X') # Stop after done
            print("Serial reading stopped.")
            
    except Exception as e:
        print(f"\nError: {e}")

def update_plot(frame, ax1_line, ax2_line):
    ax1_line.set_ydata(ch0_data)
    ax2_line.set_ydata(ch1_data)


    return ax1_line, ax2_line



def calc_amplitude(signal1, signal2, window):
    tmp_signal1 = list(signal1)[-window:]
    tmp_signal2 = list(signal2)[-window:]
    
    amp1 = max(tmp_signal1) - min(tmp_signal1)
    amp2 = max(tmp_signal2) - min(tmp_signal2)

    if amp2 == 0:
        return 0.0
        
    return amp1 / amp2


#returns a tuple
def define_baselines():
    print("Relax your muscles... Calibrating for 3 seconds.")
    # Since the serial reader runs in a separate thread, we can safely
    # sleep the main thread to allow data collection to settle.
    time.sleep(3)
    
    print("3 seconds passed. Calibration complete.")
    calibration_data0 = np.array(ch0_data)
    calibration_data1 = np.array(ch1_data)
    
    resting_value0 = np.max(calibration_data0)
    resting_value1 = np.max(calibration_data1)
    
    return (resting_value0, resting_value1)

if __name__ == "__main__":
    t = threading.Thread(target=serial_reader)
    t.daemon = True
    t.start()

    # Calculate baselines before setting up the plot
    base0, base1 = define_baselines()
    print(f"Resting baseline CH0: {base0:.2f}V | CH1: {base1:.2f}V")

    fig, (ax1, ax2) = plt.subplots(2, 1, figsize=(10, 8))

    x_data = list(range(DISPLAY_WINDOW))

    # Vastagabb vonal és nagy pöttyök (markerek) a minták helyén
    ax1_line, = ax1.plot(x_data, ch0_data, color='#1f77b4', linewidth=3, marker='o', markersize=8)
    ax1.set_title("Channel 0 (GPIO 26)")
    ax1.set_ylabel("Voltage (V)")
    ax1.set_ylim(-0.1, 3.6)
    ax1.grid(True, linestyle='-', alpha=0.5)

    ax2_line, = ax2.plot(x_data, ch1_data, color='#d62728', linewidth=3, marker='o', markersize=8)
    ax2.set_title("Channel 1")
    ax2.set_ylabel("Voltage (V)")
    ax2.set_xlabel("Sample Index")
    ax2.set_ylim(-0.1, 3.6)
    ax2.grid(True, linestyle='-', alpha=0.5)

    plt.tight_layout()
    
    # Update every 50 ms
    ani = animation.FuncAnimation(
        fig, update_plot, fargs=(ax1_line, ax2_line), 
        interval=50, blit=True
    )
    
    plt.show()
    is_running = False
    
    # give the serial thread time to cleanly stop and write 'X'
    t.join(1.0)
